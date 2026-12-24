//! Independent Tech Provider pilot. No platform OTP, dispatch, or messaging changes.
use super::{
    control_center_routes::require_recent_step_up_using, plant_staff_manager::require_owner,
};
use crate::{
    auth::{control_center::WebAdmin, middleware::check_role, AuthUser},
    error::AppError,
    state::AppState,
};
use axum::{
    extract::{Path, State},
    http::HeaderMap,
    Json,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use rand::{rngs::OsRng, RngCore};
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

type Reply = Result<Json<Value>, AppError>;
const APP_ID: &str = "1706556151136865";
const CONSENT_VERSION: &str = "meta-connect-pilot-v1";

fn pilot_enabled() -> bool {
    std::env::var("META_CONNECT_PILOT_ENABLED").as_deref() == Ok("true")
}

fn require_pilot() -> Result<(), AppError> {
    if !pilot_enabled() {
        return Err(AppError::Forbidden(
            "WhatsApp Connect pilot is not enabled".into(),
        ));
    }
    Ok(())
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 32 && id.bytes().all(|b| b.is_ascii_digit())
}

fn invalid_provider() -> AppError {
    AppError::BadRequest("Meta authorization could not be verified. Start a new signup.".into())
}

fn configuration_error() -> AppError {
    AppError::InternalError("WhatsApp Connect configuration unavailable".into())
}

struct ConnectConfig {
    secret: String,
    config_id: String,
    graph_version: String,
    key: [u8; 32],
}

impl ConnectConfig {
    fn load() -> Result<Self, AppError> {
        require_pilot()?;
        if std::env::var("META_CONNECT_EXCHANGE_ENABLED").as_deref() != Ok("true") {
            return Err(AppError::Forbidden(
                "Meta client authorization is not enabled".into(),
            ));
        }
        let read = |name| std::env::var(name).map_err(|_| configuration_error());
        let secret = read("META_CONNECT_APP_SECRET")?;
        let config_id = read("META_CONNECT_CONFIG_ID")?;
        let graph_version = read("META_CONNECT_GRAPH_VERSION")?;
        let version = graph_version
            .strip_prefix('v')
            .and_then(|v| v.split_once('.'));
        if secret.len() < 16
            || !valid_id(&config_id)
            || !version.is_some_and(|(major, minor)| valid_id(major) && valid_id(minor))
        {
            return Err(configuration_error());
        }
        let raw_key =
            hex::decode(read("META_CONNECT_TOKEN_KEY_HEX")?).map_err(|_| configuration_error())?;
        let key: [u8; 32] = raw_key.try_into().map_err(|_| configuration_error())?;
        Ok(Self {
            secret,
            config_id,
            graph_version,
            key,
        })
    }

    fn url(&self, path: &str) -> String {
        format!("https://graph.facebook.com/{}/{}", self.graph_version, path)
    }

    fn client() -> Result<reqwest::Client, AppError> {
        reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(std::time::Duration::from_secs(8))
            .build()
            .map_err(|_| configuration_error())
    }
}

async fn lock_owner(
    tx: &mut Transaction<'_, Postgres>,
    plant: Uuid,
    owner: Option<Uuid>,
) -> Result<Uuid, AppError> {
    sqlx::query_scalar::<_, Uuid>(
        "SELECT owner_id FROM rmc_plants WHERE id=$1 AND is_active AND owner_id IS NOT NULL
         AND ($2::uuid IS NULL OR owner_id=$2) FOR UPDATE",
    )
    .bind(plant)
    .bind(owner)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or_else(|| AppError::Forbidden("Active plant ownership required".into()))
}

async fn audit(
    tx: &mut Transaction<'_, Postgres>,
    actor: Uuid,
    plant: Uuid,
    action: &str,
    metadata: Value,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
         VALUES($1,$2,'meta_connect_pilot',$3,$4)",
    )
    .bind(actor)
    .bind(action)
    .bind(plant.to_string())
    .bind(metadata)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn overview(state: &AppState, plant: Uuid, owner: Option<Uuid>) -> Reply {
    let data: Value = sqlx::query_scalar(
        "SELECT jsonb_build_object('status',coalesce(c.status,'NOT_REQUESTED'),
            'revision',c.revision,'updated_at',c.updated_at,
            'waba_id',c.waba_id,'phone_number_id',c.phone_number_id,
            'token_expires_at',c.token_expires_at)
         FROM rmc_plants p LEFT JOIN meta_connect_pilots c
           ON c.plant_id=p.id AND c.owner_id=p.owner_id
         WHERE p.id=$1 AND p.is_active AND ($2::uuid IS NULL OR p.owner_id=$2)",
    )
    .bind(plant)
    .bind(owner)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound("Active plant unavailable".into()))?;
    Ok(Json(json!({
        "pilot_enabled": pilot_enabled(), "authorization_enabled": ConnectConfig::load().is_ok(),
        "messaging_enabled": false, "plant_id": plant, "connection": data
    })))
}

pub async fn owner_status(
    State(state): State<AppState>,
    owner: AuthUser,
    Path(plant): Path<Uuid>,
) -> Reply {
    require_owner(&state, &owner, plant).await?;
    overview(&state, plant, Some(owner.user_id)).await
}

pub async fn admin_status(
    State(state): State<AppState>,
    admin: WebAdmin,
    Path(plant): Path<Uuid>,
) -> Reply {
    admin.require("plant.view")?;
    admin.require("automation.manage")?;
    overview(&state, plant, None).await
}

#[derive(Deserialize)]
pub struct Consent {
    consent_version: String,
    consent: bool,
}

pub async fn request(
    State(state): State<AppState>,
    owner: AuthUser,
    Path(plant): Path<Uuid>,
    Json(body): Json<Consent>,
) -> Reply {
    require_pilot()?;
    check_role(&owner, &["owner", "plant_owner"])?;
    if !body.consent || body.consent_version != CONSENT_VERSION {
        return Err(AppError::BadRequest(
            "Explicit pilot consent required".into(),
        ));
    }
    let mut tx = state.db.begin().await?;
    lock_owner(&mut tx, plant, Some(owner.user_id)).await?;
    let revision: i32 = sqlx::query_scalar(
        "INSERT INTO meta_connect_pilots(plant_id,owner_id,status)
         VALUES($1,$2,'REQUESTED')
         ON CONFLICT(plant_id) DO UPDATE SET owner_id=EXCLUDED.owner_id,status='REQUESTED',
           revision=meta_connect_pilots.revision+1,consent_at=now(),updated_at=now(),
           state_digest=NULL,state_expires_at=NULL,waba_id=NULL,phone_number_id=NULL,
           token_ciphertext=NULL,token_expires_at=NULL
         WHERE meta_connect_pilots.owner_id<>EXCLUDED.owner_id OR meta_connect_pilots.status='WITHDRAWN'
         RETURNING revision",
    )
    .bind(plant)
    .bind(owner.user_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::Conflict("A pilot request already exists".into()))?;
    audit(
        &mut tx,
        owner.user_id,
        plant,
        "meta_connect.request",
        json!({"revision":revision,"consent_version":CONSENT_VERSION}),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"status":"REQUESTED","revision":revision})))
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Decision {
    Approve,
    Suspend,
}

#[derive(Deserialize)]
pub struct Review {
    action: Decision,
    revision: i32,
    reason: String,
}

pub async fn review(
    State(state): State<AppState>,
    admin: WebAdmin,
    headers: HeaderMap,
    Path(plant): Path<Uuid>,
    Json(body): Json<Review>,
) -> Reply {
    admin.require("plant.view")?;
    admin.require("automation.manage")?;
    let reason = body.reason.trim();
    if !(10..=500).contains(&reason.chars().count()) || reason.chars().any(char::is_control) {
        return Err(AppError::BadRequest(
            "Enter a reason of 10–500 characters".into(),
        ));
    }
    let (next, action) = match body.action {
        Decision::Approve => {
            require_pilot()?;
            ("APPROVED", "meta_connect.approve")
        }
        Decision::Suspend => ("SUSPENDED", "meta_connect.suspend"),
    };
    let mut tx = state.db.begin().await?;
    require_recent_step_up_using(&mut *tx, &admin, &headers).await?;
    let owner = lock_owner(&mut tx, plant, None).await?;
    let revision: i32 = sqlx::query_scalar(
        "UPDATE meta_connect_pilots SET status=$3,revision=revision+1,updated_at=now(),
           state_digest=NULL,state_expires_at=NULL,waba_id=NULL,phone_number_id=NULL,
           token_ciphertext=NULL,token_expires_at=NULL
         WHERE plant_id=$1 AND owner_id=$2 AND revision=$4 AND
           (($3='APPROVED' AND status='REQUESTED') OR
            ($3='SUSPENDED' AND status IN ('REQUESTED','APPROVED','CONNECTED')))
         RETURNING revision",
    )
    .bind(plant)
    .bind(owner)
    .bind(next)
    .bind(body.revision)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::Conflict("Pilot request changed. Refresh before review.".into()))?;
    audit(
        &mut tx,
        admin.user_id,
        plant,
        action,
        json!({"reason":reason,"revision":revision}),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"status":next,"revision":revision})))
}

pub async fn withdraw(
    State(state): State<AppState>,
    owner: AuthUser,
    Path(plant): Path<Uuid>,
) -> Reply {
    check_role(&owner, &["owner", "plant_owner"])?;
    let mut tx = state.db.begin().await?;
    lock_owner(&mut tx, plant, Some(owner.user_id)).await?;
    let revision: i32 = sqlx::query_scalar(
        "UPDATE meta_connect_pilots SET status='WITHDRAWN',revision=revision+1,updated_at=now(),
           state_digest=NULL,state_expires_at=NULL,waba_id=NULL,phone_number_id=NULL,
           token_ciphertext=NULL,token_expires_at=NULL
         WHERE plant_id=$1 AND owner_id=$2 AND status<>'WITHDRAWN' RETURNING revision",
    )
    .bind(plant)
    .bind(owner.user_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::Conflict("No active pilot to withdraw".into()))?;
    audit(
        &mut tx,
        owner.user_id,
        plant,
        "meta_connect.withdraw",
        json!({"revision":revision}),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"status":"WITHDRAWN","revision":revision})))
}

fn state_digest(value: &str) -> Vec<u8> {
    Sha256::digest(value.as_bytes()).to_vec()
}

pub async fn start(
    State(state): State<AppState>,
    owner: AuthUser,
    Path(plant): Path<Uuid>,
) -> Reply {
    let cfg = ConnectConfig::load()?;
    check_role(&owner, &["owner", "plant_owner"])?;
    let mut random = [0u8; 32];
    OsRng.fill_bytes(&mut random);
    let nonce = URL_SAFE_NO_PAD.encode(random);
    let mut tx = state.db.begin().await?;
    lock_owner(&mut tx, plant, Some(owner.user_id)).await?;
    let revision: i32 = sqlx::query_scalar(
        "UPDATE meta_connect_pilots SET state_digest=$3,state_expires_at=now()+interval '10 minutes',
           revision=revision+1,updated_at=now()
         WHERE plant_id=$1 AND owner_id=$2 AND status='APPROVED'
         RETURNING revision",
    )
    .bind(plant)
    .bind(owner.user_id)
    .bind(state_digest(&nonce))
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::Conflict("Pilot approval required before signup".into()))?;
    tx.commit().await?;
    Ok(Json(json!({
        "app_id":APP_ID,"config_id":cfg.config_id,"graph_version":cfg.graph_version,
        "state":nonce,"expires_in_seconds":600,"revision":revision
    })))
}

#[derive(Deserialize)]
pub struct Complete {
    state: String,
    code: String,
    waba_id: String,
    phone_number_id: String,
}

// Bind encrypted credentials to the exact tenancy and connected Meta resources.
fn token_aad(plant: Uuid, owner: Uuid, waba: &str, phone: &str) -> String {
    format!("meta-connect-v1:{APP_ID}:{plant}:{owner}:{waba}:{phone}")
}

fn seal_token(key: &[u8; 32], aad: &str, token: &str) -> Result<Vec<u8>, AppError> {
    let key =
        LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key).map_err(|_| configuration_error())?);
    let mut nonce = [0u8; 12];
    OsRng.fill_bytes(&mut nonce);
    let mut ciphertext = token.as_bytes().to_vec();
    key.seal_in_place_append_tag(
        Nonce::assume_unique_for_key(nonce),
        Aad::from(aad.as_bytes()),
        &mut ciphertext,
    )
    .map_err(|_| configuration_error())?;
    let mut result = nonce.to_vec();
    result.extend(ciphertext);
    Ok(result)
}

async fn provider_json(
    response: Result<reqwest::Response, reqwest::Error>,
) -> Result<Value, AppError> {
    let response = response.map_err(|_| invalid_provider())?;
    if !response.status().is_success() {
        return Err(invalid_provider());
    }
    response.json().await.map_err(|_| invalid_provider())
}

fn verified_permissions(data: &Value, waba: &str) -> bool {
    let has_scope = |name: &str| {
        data["scopes"]
            .as_array()
            .is_some_and(|scopes| scopes.iter().any(|s| s.as_str() == Some(name)))
    };
    let includes_waba = |name: &str| {
        data["granular_scopes"].as_array().is_some_and(|scopes| {
            scopes.iter().any(|scope| {
                scope["scope"].as_str() == Some(name)
                    && scope["target_ids"]
                        .as_array()
                        .is_some_and(|ids| ids.iter().any(|id| id.as_str() == Some(waba)))
            })
        })
    };
    data["is_valid"].as_bool() == Some(true)
        && data["app_id"].as_str() == Some(APP_ID)
        && has_scope("whatsapp_business_management")
        && has_scope("whatsapp_business_messaging")
        && includes_waba("whatsapp_business_management")
        && includes_waba("whatsapp_business_messaging")
}

async fn exchange(
    cfg: &ConnectConfig,
    body: &Complete,
) -> Result<(String, Option<DateTime<Utc>>), AppError> {
    let client = ConnectConfig::client()?;
    // Facebook Login for Business SDK returns a one-time code. No client secret in UI.
    let value = provider_json(
        client
            .get(cfg.url("oauth/access_token"))
            .query(&[
                ("client_id", APP_ID),
                ("client_secret", cfg.secret.as_str()),
                ("code", body.code.as_str()),
            ])
            .send()
            .await,
    )
    .await?;
    let token = value["access_token"]
        .as_str()
        .filter(|v| !v.is_empty() && v.len() <= 8192)
        .ok_or_else(invalid_provider)?;
    let debug = provider_json(
        client
            .get(cfg.url("debug_token"))
            .bearer_auth(format!("{APP_ID}|{}", cfg.secret))
            .query(&[("input_token", token)])
            .send()
            .await,
    )
    .await?;
    let data = &debug["data"];
    if !verified_permissions(data, &body.waba_id) {
        return Err(invalid_provider());
    }
    let expiry = data["expires_at"].as_i64().ok_or_else(invalid_provider)?;
    let expires = if expiry == 0 {
        None
    } else {
        Some(
            DateTime::<Utc>::from_timestamp(expiry, 0)
                .filter(|v| *v > Utc::now())
                .ok_or_else(invalid_provider)?,
        )
    };
    if let Some(access_expiry) = data["data_access_expires_at"].as_i64() {
        if access_expiry != 0 && access_expiry <= Utc::now().timestamp() {
            return Err(invalid_provider());
        }
    }
    let mut proof = <Hmac<Sha256> as Mac>::new_from_slice(cfg.secret.as_bytes())
        .map_err(|_| configuration_error())?;
    proof.update(token.as_bytes());
    let proof = hex::encode(proof.finalize().into_bytes());
    let phones = provider_json(
        client
            .get(cfg.url(&format!("{}/phone_numbers", body.waba_id)))
            .bearer_auth(token)
            .query(&[
                ("fields", "id"),
                ("limit", "100"),
                ("appsecret_proof", proof.as_str()),
            ])
            .send()
            .await,
    )
    .await?;
    if !phones["data"].as_array().is_some_and(|rows| {
        rows.iter()
            .any(|phone| phone["id"].as_str() == Some(body.phone_number_id.as_str()))
    }) {
        return Err(invalid_provider());
    }
    Ok((token.to_owned(), expires))
}

pub async fn complete(
    State(state): State<AppState>,
    owner: AuthUser,
    Path(plant): Path<Uuid>,
    Json(body): Json<Complete>,
) -> Reply {
    let cfg = ConnectConfig::load()?;
    check_role(&owner, &["owner", "plant_owner"])?;
    if !valid_id(&body.waba_id)
        || !valid_id(&body.phone_number_id)
        || body.state.len() != 43
        || body.code.is_empty()
        || body.code.len() > 4096
    {
        return Err(AppError::BadRequest("Invalid signup response".into()));
    }
    // Consume the nonce BEFORE external calls; replay and parallel completions cannot win.
    let mut tx = state.db.begin().await?;
    lock_owner(&mut tx, plant, Some(owner.user_id)).await?;
    let revision: i32 = sqlx::query_scalar(
        "UPDATE meta_connect_pilots SET state_digest=NULL,state_expires_at=NULL,
           revision=revision+1,updated_at=now()
         WHERE plant_id=$1 AND owner_id=$2 AND status='APPROVED'
           AND state_digest=$3 AND state_expires_at>now()
         RETURNING revision",
    )
    .bind(plant)
    .bind(owner.user_id)
    .bind(state_digest(&body.state))
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::Conflict("Signup expired or was already used. Start again.".into()))?;
    tx.commit().await?;
    let (token, expires) = exchange(&cfg, &body).await?;
    let aad = token_aad(plant, owner.user_id, &body.waba_id, &body.phone_number_id);
    let ciphertext = seal_token(&cfg.key, &aad, &token)?;
    let mut tx = state.db.begin().await?;
    lock_owner(&mut tx, plant, Some(owner.user_id)).await?;
    // An intervening suspension, withdrawal or newer signup invalidates this result.
    let result = sqlx::query(
        "UPDATE meta_connect_pilots SET status='CONNECTED',revision=revision+1,updated_at=now(),
           waba_id=$4,phone_number_id=$5,token_ciphertext=$6,token_expires_at=$7
         WHERE plant_id=$1 AND owner_id=$2 AND revision=$3 AND status='APPROVED'",
    )
    .bind(plant)
    .bind(owner.user_id)
    .bind(revision)
    .bind(&body.waba_id)
    .bind(&body.phone_number_id)
    .bind(ciphertext)
    .bind(expires)
    .execute(&mut *tx)
    .await
    .map_err(|err| {
        if err
            .as_database_error()
            .is_some_and(|db| db.is_unique_violation())
        {
            AppError::Conflict("Meta account or number already belongs to a connected plant".into())
        } else {
            // Never propagate SQL error details from a credential write.
            AppError::InternalError("WhatsApp Connect credential write failed".into())
        }
    })?;
    if result.rows_affected() != 1 {
        return Err(AppError::Conflict(
            "Pilot changed during signup. Start again.".into(),
        ));
    }
    audit(
        &mut tx,
        owner.user_id,
        plant,
        "meta_connect.connected",
        json!({"app_id":APP_ID,"revision":revision+1}),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(
        json!({"status":"CONNECTED","messaging_enabled":false}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_and_both_permissions_must_match_tenant() {
        let token = json!({
            "app_id":APP_ID,"is_valid":true,
            "scopes":["whatsapp_business_management","whatsapp_business_messaging"],
            "granular_scopes":[
                {"scope":"whatsapp_business_management","target_ids":["123"]},
                {"scope":"whatsapp_business_messaging","target_ids":["123"]}
            ]
        });
        assert!(verified_permissions(&token, "123"));
        assert!(!verified_permissions(&token, "456"));
        let mut wrong_app = token.clone();
        wrong_app["app_id"] = json!("1128506853558750");
        assert!(!verified_permissions(&wrong_app, "123"));
        let mut wrong_scope = token.clone();
        wrong_scope["granular_scopes"][1]["target_ids"] = json!(["456"]);
        assert!(!verified_permissions(&wrong_scope, "123"));
        let mut expired = token;
        expired["is_valid"] = json!(false);
        assert!(!verified_permissions(&expired, "123"));
    }

    #[test]
    fn credentials_are_encrypted_with_unique_nonces_and_bound_to_aad() {
        let key = [7u8; 32];
        let aad = token_aad(Uuid::nil(), Uuid::new_v4(), "123", "456");
        let a = seal_token(&key, &aad, "sample-token").unwrap();
        let b = seal_token(&key, &aad, "sample-token").unwrap();
        assert_ne!(a, b);
        assert!(!a.windows(12).any(|window| window == b"sample-token"));
        let decrypt = |data: Vec<u8>, associated: &str| {
            let nonce: [u8; 12] = data[..12].try_into().unwrap();
            let mut bytes = data[12..].to_vec();
            let key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &key).unwrap());
            key.open_in_place(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(associated.as_bytes()),
                &mut bytes,
            )
            .map(|plain| plain.to_vec())
        };
        assert_eq!(decrypt(a.clone(), &aad).unwrap(), b"sample-token");
        assert!(decrypt(a, "different-tenant").is_err());
    }

    #[test]
    fn ids_and_state_are_strict() {
        assert!(valid_id("123"));
        assert!(!valid_id("123/phone_numbers"));
        assert!(!valid_id("1?fields=id"));
        assert!(!valid_id(""));
        assert_eq!(state_digest("state").len(), 32);
        assert_ne!(state_digest("state"), state_digest("other"));
    }
}
