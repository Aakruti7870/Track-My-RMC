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
pub(super) const APP_ID: &str = "1706556151136865";
const CONSENT_VERSION: &str = "meta-connect-pilot-v1";
const HOSTED_CONFIG_ID: &str = "1190062010617701";

fn pilot_enabled() -> bool {
    std::env::var("META_CONNECT_PILOT_ENABLED").as_deref() == Ok("true")
}

// Lock the plant before the pilot row, matching authorization and invalidation.
async fn expire_grants_batch(db: &sqlx::PgPool) -> Result<usize, sqlx::Error> {
    let mut tx = db.begin().await?;
    let plants: Vec<Uuid> = sqlx::query_scalar(
        "SELECT p.id FROM rmc_plants p JOIN meta_connect_pilots c ON c.plant_id=p.id
         WHERE (c.status='CONNECTED' AND c.token_expires_at<=clock_timestamp())
            OR (c.status='APPROVED' AND c.state_expires_at<=clock_timestamp())
         ORDER BY coalesce(c.token_expires_at,c.state_expires_at), p.id
         LIMIT 100 FOR UPDATE OF p SKIP LOCKED",
    )
    .fetch_all(&mut *tx)
    .await?;
    for plant in &plants {
        sqlx::query("SELECT meta_connect_expire_for_plant($1)")
            .bind(plant)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(plants.len())
}

pub fn spawn_grant_expiry_worker(db: sqlx::PgPool) {
    if std::env::var("META_CONNECT_GRANT_EXPIRY_ENABLED").as_deref() != Ok("true") {
        return;
    }
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(300));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            interval.tick().await;
            if expire_grants_batch(&db).await.is_err() {
                tracing::warn!("Meta Connect local grant expiry cleanup failed");
            }
        }
    });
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

// The confirmed configuration is Meta-hosted: it has no SDK code response.
// Keep this guard even if the separate exchange flag is enabled accidentally.
fn require_sdk_configuration(config_id: &str) -> Result<(), AppError> {
    if config_id == HOSTED_CONFIG_ID {
        return Err(AppError::Forbidden(
            "Meta-hosted signup cannot use the SDK exchange route".into(),
        ));
    }
    if !valid_id(config_id) {
        return Err(configuration_error());
    }
    Ok(())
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
        require_sdk_configuration(&config_id)?;
        let graph_version = read("META_CONNECT_GRAPH_VERSION")?;
        let version = graph_version
            .strip_prefix('v')
            .and_then(|v| v.split_once('.'));
        if secret.len() < 16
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
    let forbidden = || AppError::Forbidden("Active plant ownership required".into());
    let expected_owner = match owner {
        Some(owner) => owner,
        None => sqlx::query_scalar::<_, Uuid>(
            "SELECT owner_id FROM rmc_plants
             WHERE id=$1 AND is_active AND owner_id IS NOT NULL",
        )
        .bind(plant)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or_else(forbidden)?,
    };
    // Serialize authorization with owner-account deactivation. Lock the user
    // first, then the plant, then the pilot row, matching the invalidation trigger.
    // An admin-selected owner must still own the plant after the locks are taken.
    sqlx::query_scalar::<_, Uuid>("SELECT id FROM users WHERE id=$1 AND is_active FOR SHARE")
        .bind(expected_owner)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or_else(forbidden)?;
    sqlx::query_scalar::<_, Uuid>(
        "SELECT owner_id FROM rmc_plants WHERE id=$1 AND is_active AND owner_id=$2 FOR UPDATE",
    )
    .bind(plant)
    .bind(expected_owner)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or_else(forbidden)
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
        "SELECT jsonb_build_object('status',CASE WHEN c.status='CONNECTED' AND
                c.token_expires_at<=now() THEN 'REAUTH_REQUIRED'
                ELSE coalesce(c.status,'NOT_REQUESTED') END,
            'revision',c.revision,'updated_at',c.updated_at,
            'waba_id',CASE WHEN c.token_expires_at<=now() THEN NULL ELSE c.waba_id END,
            'phone_number_id',CASE WHEN c.token_expires_at<=now() THEN NULL ELSE c.phone_number_id END,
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
    sqlx::query("SELECT meta_connect_expire_for_plant($1)")
        .bind(plant)
        .execute(&mut *tx)
        .await?;
    let revision: i32 = sqlx::query_scalar(
        "INSERT INTO meta_connect_pilots(plant_id,owner_id,status)
         VALUES($1,$2,'REQUESTED')
         ON CONFLICT(plant_id) DO UPDATE SET owner_id=EXCLUDED.owner_id,status='REQUESTED',
           revision=meta_connect_pilots.revision+1,consent_at=now(),updated_at=now(),
           state_digest=NULL,state_expires_at=NULL,waba_id=NULL,phone_number_id=NULL,
           token_ciphertext=NULL,token_expires_at=NULL
         WHERE meta_connect_pilots.owner_id<>EXCLUDED.owner_id OR meta_connect_pilots.status IN ('WITHDRAWN','REAUTH_REQUIRED')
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
        "UPDATE meta_connect_pilots SET state_digest=$3,state_expires_at=clock_timestamp()+interval '10 minutes',
           revision=revision+1,updated_at=clock_timestamp()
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

// Meta debug_token may omit targets when a scope is unrestricted, and its
// documented target_ids field permits integer IDs. Accept only explicit IDs
// for this one WABA, with no conflicting duplicate scope entry.
fn single_waba_scope(data: &Value, name: &str, waba: &str) -> bool {
    let Some(scopes) = data["granular_scopes"].as_array() else {
        return false;
    };
    let mut entries = scopes
        .iter()
        .filter(|scope| scope["scope"].as_str() == Some(name));
    let Some(entry) = entries.next() else {
        return false;
    };
    let numeric_waba = if waba.starts_with('0') {
        None
    } else {
        waba.parse::<u64>().ok()
    };
    entries.next().is_none()
        && entry["target_ids"].as_array().is_some_and(|ids| {
            !ids.is_empty()
                && ids.iter().all(|id| {
                    id.as_str() == Some(waba)
                        || id.as_u64().is_some_and(|n| numeric_waba == Some(n))
                })
        })
}

pub(super) fn verified_permissions(data: &Value, waba: &str) -> bool {
    let has_scope = |name: &str| {
        data["scopes"]
            .as_array()
            .is_some_and(|scopes| scopes.iter().any(|s| s.as_str() == Some(name)))
    };
    valid_id(waba)
        && data["is_valid"].as_bool() == Some(true)
        && data["app_id"].as_str() == Some(APP_ID)
        && [
            "whatsapp_business_management",
            "whatsapp_business_messaging",
        ]
        .iter()
        .all(|name| has_scope(name) && single_waba_scope(data, name, waba))
}

// Keep the earliest documented access deadline, not just the token deadline.
pub(super) fn effective_expiry(
    data: &Value,
    now: DateTime<Utc>,
) -> Result<Option<DateTime<Utc>>, AppError> {
    let deadline = |value: &Value| {
        let seconds = value.as_i64().ok_or_else(invalid_provider)?;
        if seconds == 0 {
            return Ok(None);
        }
        DateTime::<Utc>::from_timestamp(seconds, 0)
            .filter(|time| *time > now)
            .map(Some)
            .ok_or_else(invalid_provider)
    };
    let token = deadline(&data["expires_at"])?;
    let access = match data.get("data_access_expires_at") {
        Some(value) => deadline(value)?,
        None => None,
    };
    Ok(token.into_iter().chain(access).min())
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
    let expires = effective_expiry(data, Utc::now())?;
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

// Caller holds the owner and plant locks. Use the actual wall clock, not the
// transaction's start time: a lock wait must not extend a signup deadline.
async fn consume_signup_state(
    tx: &mut Transaction<'_, Postgres>,
    plant: Uuid,
    owner: Uuid,
    state: &str,
) -> Result<i32, AppError> {
    sqlx::query_scalar(
        "UPDATE meta_connect_pilots SET state_digest=NULL,state_expires_at=NULL,
           revision=revision+1,updated_at=clock_timestamp()
         WHERE plant_id=$1 AND owner_id=$2 AND status='APPROVED'
           AND state_digest=$3 AND state_expires_at>clock_timestamp()
         RETURNING revision",
    )
    .bind(plant)
    .bind(owner)
    .bind(state_digest(state))
    .fetch_optional(&mut **tx)
    .await?
    .ok_or_else(|| AppError::Conflict("Signup expired or was already used. Start again.".into()))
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
    let revision = consume_signup_state(&mut tx, plant, owner.user_id, &body.state).await?;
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
         WHERE plant_id=$1 AND owner_id=$2 AND revision=$3 AND status='APPROVED'
           AND ($7::timestamptz IS NULL OR $7>clock_timestamp())",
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
        let mut numeric = token.clone();
        numeric["granular_scopes"][0]["target_ids"] = json!([123]);
        numeric["granular_scopes"][1]["target_ids"] = json!([123]);
        assert!(verified_permissions(&numeric, "123"));
        for scope in 0..2 {
            for targets in [
                json!(null),
                json!([]),
                json!(["123", "456"]),
                json!([123, 456]),
                json!(["123", null]),
                json!([123.5]),
                json!(["0123"]),
                json!([true]),
            ] {
                let mut invalid = token.clone();
                invalid["granular_scopes"][scope]["target_ids"] = targets;
                assert!(!verified_permissions(&invalid, "123"));
            }
            let mut missing = token.clone();
            missing["granular_scopes"][scope]
                .as_object_mut()
                .unwrap()
                .remove("target_ids");
            assert!(!verified_permissions(&missing, "123"));
            let mut duplicate = token.clone();
            let entry = duplicate["granular_scopes"][scope].clone();
            duplicate["granular_scopes"]
                .as_array_mut()
                .unwrap()
                .push(entry);
            assert!(!verified_permissions(&duplicate, "123"));
        }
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
    fn effective_expiry_uses_earliest_valid_deadline() {
        let now = DateTime::<Utc>::from_timestamp(1000, 0).unwrap();
        let later = DateTime::<Utc>::from_timestamp(2000, 0).unwrap();
        let sooner = DateTime::<Utc>::from_timestamp(1500, 0).unwrap();
        assert_eq!(
            effective_expiry(
                &json!({"expires_at":2000,"data_access_expires_at":1500}),
                now
            )
            .unwrap(),
            Some(sooner)
        );
        assert_eq!(
            effective_expiry(&json!({"expires_at":0,"data_access_expires_at":2000}), now).unwrap(),
            Some(later)
        );
        assert_eq!(
            effective_expiry(&json!({"expires_at":2000}), now).unwrap(),
            Some(later)
        );
        assert_eq!(
            effective_expiry(&json!({"expires_at":0,"data_access_expires_at":0}), now).unwrap(),
            None
        );
        for bad in [
            json!({"expires_at":1000}),
            json!({"expires_at":2000,"data_access_expires_at":999}),
            json!({"expires_at":2000,"data_access_expires_at":"unknown"}),
            json!({"expires_at":-1}),
            json!({}),
        ] {
            assert!(effective_expiry(&bad, now).is_err());
        }
    }

    #[sqlx::test]
    async fn local_lifecycle_invalidates_only_affected_plants(db: sqlx::PgPool) {
        let mut owners = Vec::new();
        for name in ["Connect owner", "Other owner"] {
            let owner: Uuid = sqlx::query_scalar(
                "INSERT INTO users(phone,hashed_password,full_name,role)
                 VALUES($1,'unused',$2,'owner') RETURNING id",
            )
            .bind(Uuid::new_v4().simple().to_string()[..18].to_owned())
            .bind(name)
            .fetch_one(&db)
            .await
            .unwrap();
            owners.push(owner);
        }
        let mut plants = Vec::new();
        for code in ["CT1", "CT2", "CT3", "CT4", "CT5"] {
            let plant: Uuid = sqlx::query_scalar(
                "INSERT INTO rmc_plants(owner_id,name,code,latitude,longitude,address_line,city,
                    state,pincode,contact_phone,is_active)
                 VALUES($1,'Synthetic Connect plant',$2,19,73,'Test','Test','Test','0','0',true)
                 RETURNING id",
            )
            .bind(owners[0])
            .bind(code)
            .fetch_one(&db)
            .await
            .unwrap();
            plants.push(plant);
        }
        for (idx, plant) in plants.iter().enumerate().filter(|(idx, _)| *idx != 2) {
            sqlx::query(
                "INSERT INTO meta_connect_pilots(plant_id,owner_id,status,waba_id,phone_number_id,
                    token_ciphertext,token_expires_at)
                 VALUES($1,$2,'CONNECTED',$3,$4,decode('0102','hex'),
                    now()+interval '1 hour')",
            )
            .bind(plant)
            .bind(owners[0])
            .bind(format!("10{idx}"))
            .bind(format!("20{idx}"))
            .execute(&db)
            .await
            .unwrap();
        }
        sqlx::query(
            "INSERT INTO meta_connect_pilots(plant_id,owner_id,status,state_digest,state_expires_at)
             VALUES($1,$2,'APPROVED',decode(repeat('ab',32),'hex'),now()+interval '1 hour')",
        )
        .bind(plants[2])
        .bind(owners[0])
        .execute(&db)
        .await
        .unwrap();
        sqlx::query("UPDATE rmc_plants SET owner_id=$2 WHERE id=$1")
            .bind(plants[0])
            .bind(owners[1])
            .execute(&db)
            .await
            .unwrap();
        sqlx::query("UPDATE rmc_plants SET is_active=false WHERE id=$1")
            .bind(plants[2])
            .execute(&db)
            .await
            .unwrap();
        for plant in [plants[0], plants[2]] {
            let cleared: bool = sqlx::query_scalar(
                "SELECT status='WITHDRAWN' AND revision=2 AND token_ciphertext IS NULL
                    AND waba_id IS NULL AND phone_number_id IS NULL AND token_expires_at IS NULL
                    AND state_digest IS NULL AND state_expires_at IS NULL
                 FROM meta_connect_pilots WHERE plant_id=$1",
            )
            .bind(plant)
            .fetch_one(&db)
            .await
            .unwrap();
            assert!(cleared);
        }

        // Background cleanup must preserve grants without a reported deadline.
        sqlx::query("UPDATE meta_connect_pilots SET token_expires_at=NULL WHERE plant_id=$1")
            .bind(plants[4])
            .execute(&db)
            .await
            .unwrap();
        assert_eq!(expire_grants_batch(&db).await.unwrap(), 0);
        sqlx::query(
            "UPDATE meta_connect_pilots SET token_expires_at=now()-interval '1 second'
             WHERE plant_id=$1",
        )
        .bind(plants[3])
        .execute(&db)
        .await
        .unwrap();
        // Locked plants must be skipped instead of blocking current tenant operations.
        let mut locked = db.begin().await.unwrap();
        sqlx::query("SELECT id FROM rmc_plants WHERE id=$1 FOR UPDATE")
            .bind(plants[3])
            .execute(&mut *locked)
            .await
            .unwrap();
        assert_eq!(expire_grants_batch(&db).await.unwrap(), 0);
        locked.rollback().await.unwrap();
        assert_eq!(expire_grants_batch(&db).await.unwrap(), 1);
        assert_eq!(expire_grants_batch(&db).await.unwrap(), 0);
        let swept: bool = sqlx::query_scalar(
            "SELECT status='REAUTH_REQUIRED' AND revision=2 AND token_ciphertext IS NULL
                AND waba_id IS NULL AND phone_number_id IS NULL AND token_expires_at IS NULL
             FROM meta_connect_pilots WHERE plant_id=$1",
        )
        .bind(plants[3])
        .fetch_one(&db)
        .await
        .unwrap();
        assert!(swept);
        let no_deadline_intact: bool = sqlx::query_scalar(
            "SELECT status='CONNECTED' AND revision=1 AND token_ciphertext IS NOT NULL
                AND token_expires_at IS NULL FROM meta_connect_pilots WHERE plant_id=$1",
        )
        .bind(plants[4])
        .fetch_one(&db)
        .await
        .unwrap();
        assert!(no_deadline_intact);

        // An unexpired connection belonging to a different plant cannot be cleared.
        sqlx::query("SELECT meta_connect_expire_for_plant($1)")
            .bind(plants[1])
            .execute(&db)
            .await
            .unwrap();
        let intact: bool = sqlx::query_scalar(
            "SELECT status='CONNECTED' AND revision=1 AND token_ciphertext IS NOT NULL
             FROM meta_connect_pilots WHERE plant_id=$1",
        )
        .bind(plants[1])
        .fetch_one(&db)
        .await
        .unwrap();
        assert!(intact);
        sqlx::query(
            "UPDATE meta_connect_pilots SET token_expires_at=now()-interval '1 second'
             WHERE plant_id=$1",
        )
        .bind(plants[1])
        .execute(&db)
        .await
        .unwrap();
        for _ in 0..2 {
            sqlx::query("SELECT meta_connect_expire_for_plant($1)")
                .bind(plants[1])
                .execute(&db)
                .await
                .unwrap();
        }
        let expired: bool = sqlx::query_scalar(
            "SELECT status='REAUTH_REQUIRED' AND revision=2 AND token_ciphertext IS NULL
                AND waba_id IS NULL AND phone_number_id IS NULL AND token_expires_at IS NULL
             FROM meta_connect_pilots WHERE plant_id=$1",
        )
        .bind(plants[1])
        .fetch_one(&db)
        .await
        .unwrap();
        assert!(expired);
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM meta_connect_lifecycle_events")
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(count, 4);
    }

    #[sqlx::test]
    async fn inactive_owner_clears_only_its_own_pending_and_connected_grants(db: sqlx::PgPool) {
        let mut owners = Vec::new();
        for name in ["Disabled Connect owner", "Unrelated Connect owner"] {
            let owner: Uuid = sqlx::query_scalar(
                "INSERT INTO users(phone,hashed_password,full_name,role)
                 VALUES($1,'unused',$2,'owner') RETURNING id",
            )
            .bind(Uuid::new_v4().simple().to_string()[..18].to_owned())
            .bind(name)
            .fetch_one(&db)
            .await
            .unwrap();
            owners.push(owner);
        }

        let mut plants = Vec::new();
        for (index, code) in ["DC1", "DC2", "DC3", "DC4"].iter().enumerate() {
            let owner = if index == 3 { owners[1] } else { owners[0] };
            let plant: Uuid = sqlx::query_scalar(
                "INSERT INTO rmc_plants(owner_id,name,code,latitude,longitude,address_line,city,
                    state,pincode,contact_phone,is_active)
                 VALUES($1,'Synthetic Connect plant',$2,19,73,'Test','Test','Test','0','0',true)
                 RETURNING id",
            )
            .bind(owner)
            .bind(*code)
            .fetch_one(&db)
            .await
            .unwrap();
            plants.push(plant);
        }
        for (index, owner) in [(0, owners[0]), (3, owners[1])] {
            sqlx::query(
                "INSERT INTO meta_connect_pilots(plant_id,owner_id,status,waba_id,phone_number_id,
                    token_ciphertext,token_expires_at)
                 VALUES($1,$2,'CONNECTED',$3,$4,decode('0102','hex'),
                    now()+interval '1 hour')",
            )
            .bind(plants[index])
            .bind(owner)
            .bind(format!("810{index}"))
            .bind(format!("820{index}"))
            .execute(&db)
            .await
            .unwrap();
        }
        sqlx::query(
            "INSERT INTO meta_connect_pilots(plant_id,owner_id,status,state_digest,state_expires_at)
             VALUES($1,$2,'APPROVED',decode(repeat('ab',32),'hex'),now()+interval '1 hour')",
        )
        .bind(plants[1])
        .bind(owners[0])
        .execute(&db)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO meta_connect_pilots(plant_id,owner_id,status) VALUES($1,$2,'REQUESTED')",
        )
        .bind(plants[2])
        .bind(owners[0])
        .execute(&db)
        .await
        .unwrap();

        // Deactivation must wait for an in-progress Connect authorization that
        // has locked the current active owner. The timeout avoids a hanging test.
        let mut authorizing = db.begin().await.unwrap();
        assert_eq!(
            lock_owner(&mut authorizing, plants[0], Some(owners[0]))
                .await
                .unwrap(),
            owners[0]
        );
        let mut disabling = db.begin().await.unwrap();
        sqlx::query("SET LOCAL lock_timeout = '200ms'")
            .execute(&mut *disabling)
            .await
            .unwrap();
        let err = sqlx::query("UPDATE users SET is_active=false WHERE id=$1")
            .bind(owners[0])
            .execute(&mut *disabling)
            .await
            .unwrap_err();
        assert_eq!(
            err.as_database_error().and_then(|e| e.code()).as_deref(),
            Some("55P03")
        );
        disabling.rollback().await.unwrap();
        authorizing.rollback().await.unwrap();

        // Rollback preserves the prior authorization and emits no durable event.
        let mut rollback = db.begin().await.unwrap();
        sqlx::query("UPDATE users SET is_active=false WHERE id=$1")
            .bind(owners[0])
            .execute(&mut *rollback)
            .await
            .unwrap();
        rollback.rollback().await.unwrap();
        let before: i64 = sqlx::query_scalar("SELECT count(*) FROM meta_connect_lifecycle_events")
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(before, 0);

        for _ in 0..2 {
            sqlx::query("UPDATE users SET is_active=false WHERE id=$1")
                .bind(owners[0])
                .execute(&db)
                .await
                .unwrap();
        }
        for plant in &plants[..3] {
            let cleared: bool = sqlx::query_scalar(
                "SELECT status='WITHDRAWN' AND revision=2 AND token_ciphertext IS NULL
                    AND waba_id IS NULL AND phone_number_id IS NULL AND token_expires_at IS NULL
                    AND state_digest IS NULL AND state_expires_at IS NULL
                 FROM meta_connect_pilots WHERE plant_id=$1",
            )
            .bind(plant)
            .fetch_one(&db)
            .await
            .unwrap();
            assert!(cleared);
        }
        let unaffected: bool = sqlx::query_scalar(
            "SELECT status='CONNECTED' AND revision=1 AND token_ciphertext IS NOT NULL
             FROM meta_connect_pilots WHERE plant_id=$1",
        )
        .bind(plants[3])
        .fetch_one(&db)
        .await
        .unwrap();
        assert!(unaffected);

        // Owner and admin paths both reject an inactive plant owner.
        for expected in [Some(owners[0]), None] {
            let mut tx = db.begin().await.unwrap();
            assert!(matches!(
                lock_owner(&mut tx, plants[0], expected).await,
                Err(AppError::Forbidden(_))
            ));
            tx.rollback().await.unwrap();
        }
        sqlx::query("UPDATE users SET is_active=true WHERE id=$1")
            .bind(owners[0])
            .execute(&db)
            .await
            .unwrap();
        // Reactivation authorizes a fresh request only; no old grant or signup state returns.
        let mut active = db.begin().await.unwrap();
        assert_eq!(
            lock_owner(&mut active, plants[0], Some(owners[0]))
                .await
                .unwrap(),
            owners[0]
        );
        let still_withdrawn: bool = sqlx::query_scalar(
            "SELECT status='WITHDRAWN' AND revision=2 AND token_ciphertext IS NULL
             FROM meta_connect_pilots WHERE plant_id=$1",
        )
        .bind(plants[0])
        .fetch_one(&mut *active)
        .await
        .unwrap();
        assert!(still_withdrawn);
        active.rollback().await.unwrap();
        let events: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM meta_connect_lifecycle_events WHERE reason='owner_account_deactivated'",
        )
        .fetch_one(&db)
        .await
        .unwrap();
        assert_eq!(events, 3);
    }

    #[sqlx::test]
    async fn signup_state_deadline_uses_wall_clock_and_cleanup_is_tenant_scoped(db: sqlx::PgPool) {
        let mut owners = Vec::new();
        for name in ["Expired signup owner", "Other signup owner"] {
            let owner: Uuid = sqlx::query_scalar(
                "INSERT INTO users(phone,hashed_password,full_name,role)
                 VALUES($1,'unused',$2,'owner') RETURNING id",
            )
            .bind(Uuid::new_v4().simple().to_string()[..18].to_owned())
            .bind(name)
            .fetch_one(&db)
            .await
            .unwrap();
            owners.push(owner);
        }
        let mut plants = Vec::new();
        let nonce = "synthetic-expired-state";
        for (index, code) in ["ST1", "ST2", "ST3"].iter().enumerate() {
            let owner = if index == 0 { owners[0] } else { owners[1] };
            let plant: Uuid = sqlx::query_scalar(
                "INSERT INTO rmc_plants(owner_id,name,code,latitude,longitude,address_line,city,
                    state,pincode,contact_phone,is_active)
                 VALUES($1,'Synthetic Connect plant',$2,19,73,'Test','Test','Test','0','0',true)
                 RETURNING id",
            )
            .bind(owner)
            .bind(*code)
            .fetch_one(&db)
            .await
            .unwrap();
            plants.push(plant);
            sqlx::query(
                "INSERT INTO meta_connect_pilots(plant_id,owner_id,status,state_digest,state_expires_at)
                 VALUES($1,$2,'APPROVED',$3,CASE WHEN $3::bytea IS NULL THEN NULL
                      ELSE clock_timestamp()+interval '1 hour' END)",
            )
            .bind(plant)
            .bind(owner)
            .bind(if index == 2 { None } else { Some(state_digest(nonce)) })
            .execute(&db)
            .await
            .unwrap();
        }

        // A transaction that began before the deadline cannot consume state
        // after a lock wait (or other delay) has crossed the deadline.
        let mut stale_tx = db.begin().await.unwrap();
        lock_owner(&mut stale_tx, plants[0], Some(owners[0]))
            .await
            .unwrap();
        sqlx::query(
            "UPDATE meta_connect_pilots SET state_expires_at=now()+interval '50 milliseconds'
             WHERE plant_id=$1",
        )
        .bind(plants[0])
        .execute(&mut *stale_tx)
        .await
        .unwrap();
        sqlx::query("SELECT pg_sleep(0.1)")
            .execute(&mut *stale_tx)
            .await
            .unwrap();
        let crossed: bool = sqlx::query_scalar(
            "SELECT now()<state_expires_at AND clock_timestamp()>=state_expires_at
             FROM meta_connect_pilots WHERE plant_id=$1",
        )
        .bind(plants[0])
        .fetch_one(&mut *stale_tx)
        .await
        .unwrap();
        assert!(crossed);
        assert!(matches!(
            consume_signup_state(&mut stale_tx, plants[0], owners[0], nonce).await,
            Err(AppError::Conflict(_))
        ));
        stale_tx.commit().await.unwrap();

        let mut locked = db.begin().await.unwrap();
        lock_owner(&mut locked, plants[0], Some(owners[0]))
            .await
            .unwrap();
        assert_eq!(expire_grants_batch(&db).await.unwrap(), 0);
        locked.rollback().await.unwrap();

        assert_eq!(expire_grants_batch(&db).await.unwrap(), 1);
        assert_eq!(expire_grants_batch(&db).await.unwrap(), 0);
        let cleared: bool = sqlx::query_scalar(
            "SELECT status='APPROVED' AND revision=2 AND state_digest IS NULL
                    AND state_expires_at IS NULL AND token_ciphertext IS NULL
             FROM meta_connect_pilots WHERE plant_id=$1",
        )
        .bind(plants[0])
        .fetch_one(&db)
        .await
        .unwrap();
        assert!(cleared);
        let events: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM meta_connect_lifecycle_events
             WHERE reason='signup_state_expired' AND plant_id=$1 AND revision=2",
        )
        .bind(plants[0])
        .fetch_one(&db)
        .await
        .unwrap();
        assert_eq!(events, 1);

        let mut fresh_tx = db.begin().await.unwrap();
        lock_owner(&mut fresh_tx, plants[1], Some(owners[1]))
            .await
            .unwrap();
        assert!(matches!(
            consume_signup_state(&mut fresh_tx, plants[1], owners[0], nonce).await,
            Err(AppError::Conflict(_))
        ));
        assert!(matches!(
            consume_signup_state(&mut fresh_tx, plants[1], owners[1], "wrong-state").await,
            Err(AppError::Conflict(_))
        ));
        assert_eq!(
            consume_signup_state(&mut fresh_tx, plants[1], owners[1], nonce)
                .await
                .unwrap(),
            2
        );
        assert!(matches!(
            consume_signup_state(&mut fresh_tx, plants[1], owners[1], nonce).await,
            Err(AppError::Conflict(_))
        ));
        fresh_tx.commit().await.unwrap();

        let untouched: bool = sqlx::query_scalar(
            "SELECT status='APPROVED' AND revision=1 AND state_digest IS NULL
                    AND state_expires_at IS NULL
             FROM meta_connect_pilots WHERE plant_id=$1",
        )
        .bind(plants[2])
        .fetch_one(&db)
        .await
        .unwrap();
        assert!(untouched);
        let total: i64 = sqlx::query_scalar("SELECT count(*) FROM meta_connect_lifecycle_events")
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(total, 1);
    }

    #[test]
    fn hosted_configuration_refuses_sdk_exchange() {
        assert!(matches!(
            require_sdk_configuration(HOSTED_CONFIG_ID),
            Err(AppError::Forbidden(_))
        ));
        assert!(require_sdk_configuration("invalid").is_err());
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
