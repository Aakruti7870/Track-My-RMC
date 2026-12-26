//! Isolated Meta App Review test console; never routes customer messages.
use super::control_center_routes::require_recent_step_up_using;
use crate::{auth::control_center::WebAdmin, error::AppError, state::AppState};
use axum::{
    extract::{Path, State},
    http::HeaderMap,
    Json,
};
use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::Sha256;
use uuid::Uuid;

const APP_ID: &str = "1706556151136865";
pub(super) const TEST_DISPLAY_NUMBER: &str = "15556473430";
const TEST_WABA_ID: &str = "1696717072249614";
const TEST_PHONE_ID: &str = "1573030635885938";
const TEST_TEMPLATE: &str = "trackmyrmc_connect_review_order";
const TEST_TEMPLATE_BODY: &str =
    "Your concrete order {{1}} has been confirmed. We will notify you once dispatched.";
type Reply = Result<Json<Value>, AppError>;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewAction {
    SendTest,
    CreateTemplate,
}

impl ReviewAction {
    fn label(&self) -> &'static str {
        match self {
            Self::SendTest => "send_test",
            Self::CreateTemplate => "create_template",
        }
    }

    fn payload(&self, recipient: &str) -> Value {
        match self {
            Self::SendTest => json!({
                "messaging_product": "whatsapp",
                "to": recipient,
                "type": "template",
                "template": {"name":"hello_world","language":{"code":"en_US"}}
            }),
            Self::CreateTemplate => json!({
                "name": TEST_TEMPLATE,
                "language": "en_US",
                "category": "UTILITY",
                "components": [{
                    "type": "BODY",
                    "text": TEST_TEMPLATE_BODY,
                    "example": {"body_text": [["DEMO-001"]]}
                }]
            }),
        }
    }
}

#[derive(Deserialize)]
pub struct ReviewRequest {
    action: ReviewAction,
    confirmed: bool,
}

fn valid_digits(value: &str) -> bool {
    !value.is_empty() && value.len() <= 32 && value.bytes().all(|c| c.is_ascii_digit())
}

// Dashboard-provided IDs are a local allowlist, not proof of provider ownership.
fn valid_test_identity(waba: &str, phone: &str, recipient: &str) -> bool {
    waba == TEST_WABA_ID
        && phone == TEST_PHONE_ID
        && valid_digits(recipient)
        && !recipient.starts_with('0')
        && (8..=15).contains(&recipient.len())
        && recipient != TEST_DISPLAY_NUMBER
}

pub(super) fn digits_only(value: &str) -> String {
    value.chars().filter(char::is_ascii_digit).collect()
}

fn unavailable() -> AppError {
    AppError::Forbidden("Meta App Review test console is not configured or enabled".into())
}

fn provider_error() -> AppError {
    AppError::BadRequest(
        "Meta test request could not be verified or accepted. Check test credentials and the Meta dashboard; do not retry blindly.".into(),
    )
}

pub(super) struct Settings {
    token: String,
    pub(super) secret: String,
    version: String,
    pub(super) waba: String,
    pub(super) phone: String,
    pub(super) recipient: String,
}

impl Settings {
    pub(super) fn load() -> Result<Self, AppError> {
        if std::env::var("META_CONNECT_REVIEW_ENABLED").as_deref() != Ok("true") {
            return Err(unavailable());
        }
        Self::load_config()
    }

    fn diagnostics_enabled() -> bool {
        std::env::var("META_CONNECT_REVIEW_PREFLIGHT_ENABLED").as_deref() == Ok("true")
            || std::env::var("META_CONNECT_REVIEW_ENABLED").as_deref() == Ok("true")
    }

    fn load_config() -> Result<Self, AppError> {
        let get = |name| std::env::var(name).map_err(|_| unavailable());
        let token = get("META_CONNECT_REVIEW_TOKEN")?;
        let secret = get("META_CONNECT_APP_SECRET")?;
        let version = get("META_CONNECT_GRAPH_VERSION")?;
        let waba = get("META_CONNECT_REVIEW_WABA_ID")?;
        let phone = get("META_CONNECT_REVIEW_PHONE_ID")?;
        let recipient = get("META_CONNECT_REVIEW_RECIPIENT")?;
        let valid_version = version
            .strip_prefix('v')
            .and_then(|v| v.split_once('.'))
            .is_some_and(|(a, b)| valid_digits(a) && valid_digits(b));
        if token.len() < 16
            || secret.len() < 16
            || !valid_version
            || !valid_test_identity(&waba, &phone, &recipient)
        {
            return Err(unavailable());
        }
        Ok(Self {
            token,
            secret,
            version,
            waba,
            phone,
            recipient,
        })
    }

    fn url(&self, path: &str) -> String {
        format!("https://graph.facebook.com/{}/{}", self.version, path)
    }

    fn proof(&self) -> Result<String, AppError> {
        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(self.secret.as_bytes())
            .map_err(|_| unavailable())?;
        mac.update(self.token.as_bytes());
        Ok(hex::encode(mac.finalize().into_bytes()))
    }
}

async fn graph_json(request: reqwest::RequestBuilder) -> Result<Value, AppError> {
    let response = request.send().await.map_err(|_| provider_error())?;
    if !response.status().is_success() {
        return Err(provider_error());
    }
    response.json().await.map_err(|_| provider_error())
}

// A partial/paginated provider result cannot establish an exact match.
fn single_complete_row(value: &Value) -> Option<&Value> {
    let complete_page = match value.get("paging") {
        None => true,
        Some(paging) => paging
            .as_object()
            .is_some_and(|object| !object.contains_key("next") && !object.contains_key("previous")),
    };
    let [row] = value["data"].as_array()?.as_slice() else {
        return None;
    };
    complete_page.then_some(row)
}

fn test_phone_matches(value: &Value, phone: &str) -> bool {
    // Template creation is account-wide, so membership alone is not enough.
    single_complete_row(value).is_some_and(|row| {
        row["id"].as_str() == Some(phone)
            && row["display_phone_number"]
                .as_str()
                .is_some_and(|n| digits_only(n) == TEST_DISPLAY_NUMBER)
    })
}

fn known_template_status(value: &Value) -> Option<&str> {
    value.as_str().filter(|status| {
        matches!(
            *status,
            "APPROVED"
                | "IN_APPEAL"
                | "PENDING"
                | "REJECTED"
                | "PENDING_DELETION"
                | "DELETED"
                | "DISABLED"
                | "PAUSED"
                | "LIMIT_EXCEEDED"
                | "ARCHIVED"
        )
    })
}

// Meta documents the WABA message_templates collection and name filter.
// Only the exact locally submitted ID, name, language, category and fixed
// body can constitute read-back evidence. Never treat a status as approval
// of our application permissions.
fn matching_template_status<'a>(value: &'a Value, id: &str) -> Option<&'a str> {
    if !valid_digits(id) {
        return None;
    }
    let row = single_complete_row(value)?;
    let [component] = row["components"].as_array()?.as_slice() else {
        return None;
    };
    if row["id"].as_str() != Some(id)
        || row["name"].as_str() != Some(TEST_TEMPLATE)
        || row["language"].as_str() != Some("en_US")
        || row["category"].as_str() != Some("UTILITY")
        || component["type"].as_str() != Some("BODY")
        || component["text"].as_str() != Some(TEST_TEMPLATE_BODY)
    {
        return None;
    }
    known_template_status(&row["status"])
}

fn valid_grant(data: &Value, waba: &str, now: DateTime<Utc>) -> bool {
    waba == TEST_WABA_ID
        && super::meta_connect::effective_expiry(data, now).is_ok()
        && super::meta_connect::verified_permissions(data, waba)
}

// Only sanitized, fixed reason codes can reach the administrator. Never expose
// a credential, provider error body, raw grant, account list or recipient.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PreflightStatus {
    ProviderUnavailable,
    TokenUnverified,
    GrantUnverified,
    PhoneUnverified,
    Verified,
}

impl PreflightStatus {
    fn label(self) -> &'static str {
        match self {
            Self::ProviderUnavailable => "provider_unavailable",
            Self::TokenUnverified => "token_unverified",
            Self::GrantUnverified => "grant_unverified",
            Self::PhoneUnverified => "phone_unverified",
            Self::Verified => "verified",
        }
    }
}

fn token_status(data: &Value, waba: &str, now: DateTime<Utc>) -> PreflightStatus {
    if data["is_valid"].as_bool() != Some(true)
        || data["app_id"].as_str() != Some(APP_ID)
        || super::meta_connect::effective_expiry(data, now).is_err()
    {
        PreflightStatus::TokenUnverified
    } else if !valid_grant(data, waba, now) {
        PreflightStatus::GrantUnverified
    } else {
        PreflightStatus::Verified
    }
}

fn review_client() -> Result<reqwest::Client, AppError> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|_| unavailable())
}

// Shared by read-only diagnostics and all provider mutations. The latter
// always rerun these checks, regardless of any earlier diagnostic result.
async fn verify_provider(
    config: &Settings,
    client: &reqwest::Client,
) -> Result<(), PreflightStatus> {
    let token_info = graph_json(
        client
            .get(config.url("debug_token"))
            .bearer_auth(format!("{APP_ID}|{}", config.secret))
            .query(&[("input_token", config.token.as_str())]),
    )
    .await
    .map_err(|_| PreflightStatus::ProviderUnavailable)?;
    let status = token_status(&token_info["data"], &config.waba, Utc::now());
    if status != PreflightStatus::Verified {
        return Err(status);
    }
    let proof = config
        .proof()
        .map_err(|_| PreflightStatus::ProviderUnavailable)?;
    let phones = graph_json(
        client
            .get(config.url(&format!("{}/phone_numbers", config.waba)))
            .bearer_auth(&config.token)
            .query(&[
                ("fields", "id,display_phone_number"),
                ("limit", "100"),
                ("appsecret_proof", proof.as_str()),
            ]),
    )
    .await
    .map_err(|_| PreflightStatus::ProviderUnavailable)?;
    if !test_phone_matches(&phones, &config.phone) {
        return Err(PreflightStatus::PhoneUnverified);
    }
    Ok(())
}

fn authorize(admin: &WebAdmin) -> Result<(), AppError> {
    admin.require("plant.view")?;
    admin.require("automation.manage")
}

pub async fn status(admin: WebAdmin) -> Reply {
    authorize(&admin)?;
    let configured = Settings::load_config().is_ok();
    Ok(Json(json!({
        "enabled": Settings::load().is_ok(),
        "diagnostics_enabled": Settings::diagnostics_enabled() && configured,
        "configured": configured,
    })))
}

// Read-only check, independently gated; no send, template or client action.
pub async fn preflight(
    State(state): State<AppState>,
    admin: WebAdmin,
    headers: HeaderMap,
) -> Reply {
    authorize(&admin)?;
    if !Settings::diagnostics_enabled() {
        return Err(unavailable());
    }
    let config = Settings::load_config()?;
    let mut tx = state.db.begin().await?;
    require_recent_step_up_using(&mut *tx, &admin, &headers).await?;
    let claimed: Option<String> = sqlx::query_scalar(
        "INSERT INTO meta_connect_review_attempts(action,last_attempt_at)
         VALUES('preflight',clock_timestamp()) ON CONFLICT(action) DO UPDATE
         SET last_attempt_at=EXCLUDED.last_attempt_at
         WHERE meta_connect_review_attempts.last_attempt_at < clock_timestamp()-interval '60 seconds'
         RETURNING action",
    )
    .fetch_optional(&mut *tx)
    .await?;
    if claimed.is_none() {
        return Err(AppError::RateLimited(
            "Wait at least 60 seconds before checking Meta authorization again".into(),
        ));
    }
    sqlx::query(
        "INSERT INTO audit_logs(user_id,action,resource_type,metadata)
         VALUES($1,'meta_connect.review_attempt','meta_connect_test',$2)",
    )
    .bind(admin.user_id)
    .bind(json!({"action":"preflight","app_id":APP_ID}))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    let client = review_client()?;
    let status = match verify_provider(&config, &client).await {
        Ok(()) => PreflightStatus::Verified,
        Err(status) => status,
    };
    sqlx::query(
        "INSERT INTO audit_logs(user_id,action,resource_type,metadata)
         VALUES($1,'meta_connect.review_preflight','meta_connect_test',$2)",
    )
    .bind(admin.user_id)
    .bind(json!({"status":status.label(),"app_id":APP_ID}))
    .execute(&state.db)
    .await?;
    Ok(Json(json!({"status": status.label()})))
}

pub async fn execute(
    State(state): State<AppState>,
    admin: WebAdmin,
    headers: HeaderMap,
    Json(body): Json<ReviewRequest>,
) -> Reply {
    authorize(&admin)?;
    let config = Settings::load()?;
    if !body.confirmed {
        return Err(AppError::BadRequest(
            "Explicit test action confirmation required".into(),
        ));
    }
    let action = body.action.label();
    let mut tx = state.db.begin().await?;
    require_recent_step_up_using(&mut *tx, &admin, &headers).await?;
    // A global persistent cooldown persists across sessions and server replicas.
    let claimed: Option<String> = sqlx::query_scalar(
        "INSERT INTO meta_connect_review_attempts(action,last_attempt_at)
         VALUES($1,clock_timestamp()) ON CONFLICT(action) DO UPDATE
         SET last_attempt_at=EXCLUDED.last_attempt_at
         WHERE meta_connect_review_attempts.last_attempt_at < clock_timestamp()-interval '60 seconds'
         RETURNING action",
    )
    .bind(action)
    .fetch_optional(&mut *tx)
    .await?;
    if claimed.is_none() {
        return Err(AppError::RateLimited(
            "Wait at least 60 seconds before retrying a test action".into(),
        ));
    }
    sqlx::query(
        "INSERT INTO audit_logs(user_id,action,resource_type,metadata)
         VALUES($1,'meta_connect.review_attempt','meta_connect_test',$2)",
    )
    .bind(admin.user_id)
    .bind(json!({"action":action,"app_id":APP_ID}))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    let client = review_client()?;
    verify_provider(&config, &client)
        .await
        .map_err(|_| provider_error())?;
    let proof = config.proof()?;
    let path = match body.action {
        ReviewAction::SendTest => format!("{}/messages", config.phone),
        ReviewAction::CreateTemplate => format!("{}/message_templates", config.waba),
    };
    let mut payload = body.action.payload(&config.recipient);
    let attempt_id = if matches!(body.action, ReviewAction::SendTest) {
        let id = Uuid::new_v4();
        sqlx::query(
            "DELETE FROM meta_connect_review_sends WHERE created_at<now()-interval '7 days'",
        )
        .execute(&state.db)
        .await?;
        // The attempt exists before the provider call to handle an immediate receipt.
        sqlx::query(
            "INSERT INTO meta_connect_review_sends(attempt_id,waba_id,phone_number_id)
             VALUES($1,$2,$3)",
        )
        .bind(id)
        .bind(&config.waba)
        .bind(&config.phone)
        .execute(&state.db)
        .await?;
        payload["biz_opaque_callback_data"] = json!(id.to_string());
        Some(id)
    } else {
        None
    };
    let result = graph_json(
        client
            .post(config.url(&path))
            .bearer_auth(&config.token)
            .query(&[("appsecret_proof", proof.as_str())])
            .json(&payload),
    )
    .await?;
    let safe_result = match body.action {
        ReviewAction::SendTest => {
            let id = result["messages"][0]["id"]
                .as_str()
                .ok_or_else(provider_error)?;
            if !super::meta_connect_review_webhook::valid_message_id(id) {
                return Err(provider_error());
            }
            json!({
                "action":action,"message_id":id,"attempt_id":attempt_id,"status":"accepted_by_meta"
            })
        }
        ReviewAction::CreateTemplate => {
            let id = result["id"]
                .as_str()
                .filter(|id| valid_digits(id))
                .ok_or_else(provider_error)?;
            let status = known_template_status(&result["status"]).unwrap_or("UNKNOWN");
            // This is a best-effort read from the same preflight-verified test
            // WABA, not another submission. A missing/mismatched read-back
            // must not turn an accepted creation into a retryable failure.
            let readback = graph_json(
                client
                    .get(config.url(&path))
                    .bearer_auth(&config.token)
                    .query(&[
                        ("name", TEST_TEMPLATE),
                        ("fields", "id,name,language,category,status,components"),
                        ("limit", "100"),
                        ("appsecret_proof", proof.as_str()),
                    ])
                    .timeout(std::time::Duration::from_secs(3)),
            )
            .await
            .ok();
            let observed = readback
                .as_ref()
                .and_then(|value| matching_template_status(value, id));
            json!({
                "action":action,"template_id":id,"template_name":TEST_TEMPLATE,
                "status":status,"template_readback_verified":observed.is_some(),
                "template_readback_status":observed
            })
        }
    };
    let persist_error = |_| {
        AppError::InternalError(
            "Meta accepted the test action but recording failed; consult Meta before retrying"
                .into(),
        )
    };
    let mut tx = state.db.begin().await.map_err(persist_error)?;
    if let Some(id) = attempt_id {
        let message = safe_result["message_id"]
            .as_str()
            .ok_or_else(provider_error)?;
        let bound = super::meta_connect_review_webhook::bind_accepted_message(&mut tx, id, message)
            .await
            .map_err(persist_error)?;
        if !bound {
            return Err(AppError::InternalError(
                "Meta accepted the message but correlation failed; do not retry blindly".into(),
            ));
        }
    }
    sqlx::query(
        "INSERT INTO audit_logs(user_id,action,resource_type,metadata)
         VALUES($1,'meta_connect.review_accepted','meta_connect_test',$2)",
    )
    .bind(admin.user_id)
    .bind(&safe_result)
    .execute(&mut *tx)
    .await
    .map_err(persist_error)?;
    tx.commit().await.map_err(persist_error)?;
    Ok(Json(safe_result))
}

pub async fn receipt(
    State(state): State<AppState>,
    admin: WebAdmin,
    Path(attempt): Path<Uuid>,
) -> Reply {
    authorize(&admin)?;
    let cfg = Settings::load()?;
    let message = sqlx::query_scalar::<_, String>(
        "SELECT message_id FROM meta_connect_review_sends WHERE attempt_id=$1
         AND waba_id=$2 AND phone_number_id=$3 AND message_id IS NOT NULL
         AND created_at>now()-interval '7 days'",
    )
    .bind(attempt)
    .bind(&cfg.waba)
    .bind(&cfg.phone)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound("No matching accepted test message".into()))?;
    let statuses: Vec<String> = sqlx::query_scalar(
        "SELECT status FROM meta_connect_review_receipts
         WHERE attempt_id=$1 AND message_id=$2 ORDER BY provider_timestamp,status",
    )
    .bind(attempt)
    .bind(&message)
    .fetch_all(&state.db)
    .await?;
    let delivered = statuses.iter().any(|s| s == "delivered" || s == "read");
    Ok(Json(json!({
        "attempt_id":attempt,"message_id":message,"signed_statuses":statuses,
        "delivery_verified":delivered
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_non_test_phone_and_unmatched_id() {
        let test = json!({"data":[{"id":"123","display_phone_number":"+1 (555) 647-3430"}]});
        assert!(test_phone_matches(&test, "123"));
        assert!(!test_phone_matches(&test, "456"));
        let production = json!({"data":[{"id":"123","display_phone_number":"+91 9000000000"}]});
        assert!(!test_phone_matches(&production, "123"));
    }

    #[test]
    fn test_phone_requires_one_complete_unambiguous_result_page() {
        let test = json!({"data":[{"id":"123","display_phone_number":"+1 (555) 647-3430"}]});
        let mut cursors_only = test.clone();
        cursors_only["paging"] = json!({"cursors":{"before":"opaque","after":"opaque"}});
        assert!(test_phone_matches(&cursors_only, "123"));

        for paging in [
            json!({"next":"https://example.invalid/next"}),
            json!({"previous":"https://example.invalid/previous"}),
            json!({"next":null}),
            json!("malformed"),
            Value::Null,
        ] {
            let mut incomplete = test.clone();
            incomplete["paging"] = paging;
            assert!(!test_phone_matches(&incomplete, "123"));
        }
        let mut mixed = test.clone();
        mixed["data"] = json!([
            {"id":"123","display_phone_number":"+1 (555) 647-3430"},
            {"id":"789","display_phone_number":"15550001111"}
        ]);
        assert!(!test_phone_matches(&mixed, "123"));
        mixed["data"] = json!([test["data"][0].clone(), test["data"][0].clone()]);
        assert!(!test_phone_matches(&mixed, "123"));
        assert!(!test_phone_matches(&json!({"data":[]}), "123"));
        assert!(!test_phone_matches(&json!({"data":{}}), "123"));
    }

    #[test]
    fn exact_review_identity_and_separate_recipient_required() {
        assert!(valid_test_identity(
            TEST_WABA_ID,
            TEST_PHONE_ID,
            "15550001111"
        ));
        assert!(!valid_test_identity(
            TEST_WABA_ID,
            TEST_PHONE_ID,
            "015550001111"
        ));
        assert!(!valid_test_identity("123", TEST_PHONE_ID, "15550001111"));
        assert!(!valid_test_identity(TEST_WABA_ID, "456", "15550001111"));
        assert!(!valid_test_identity(
            TEST_WABA_ID,
            TEST_PHONE_ID,
            TEST_DISPLAY_NUMBER
        ));
        assert!(!valid_test_identity(
            TEST_WABA_ID,
            TEST_PHONE_ID,
            "+1 555 000 1111"
        ));
    }

    #[test]
    fn grant_requires_unexpired_access_and_exact_test_waba() {
        let now = DateTime::<Utc>::from_timestamp(1800000000, 0).unwrap();
        let base = json!({
            "is_valid": true, "app_id": APP_ID,
            "expires_at": 1800000600, "data_access_expires_at": 1800000300,
            "scopes": ["whatsapp_business_management", "whatsapp_business_messaging"],
            "granular_scopes": [
                {"scope": "whatsapp_business_management", "target_ids": [TEST_WABA_ID]},
                {"scope": "whatsapp_business_messaging", "target_ids": [TEST_WABA_ID]}
            ]
        });
        assert!(valid_grant(&base, TEST_WABA_ID, now));
        assert!(!valid_grant(&base, "123", now));
        for (field, value) in [
            ("expires_at", json!(1799999999)),
            ("data_access_expires_at", json!(1800000000)),
            ("expires_at", json!("1800000600")),
            ("is_valid", json!(false)),
            ("app_id", json!("123")),
            ("scopes", json!(["whatsapp_business_management"])),
            (
                "granular_scopes",
                json!([{"scope": "whatsapp_business_management",
                "target_ids": ["123"]}]),
            ),
        ] {
            let mut invalid = base.clone();
            invalid[field] = value;
            assert!(!valid_grant(&invalid, TEST_WABA_ID, now));
        }
        // A real dashboard preflight returned both general scopes but no target
        // IDs for either. This is not evidence of an isolated grant.
        let mut unscoped = base.clone();
        unscoped["granular_scopes"] = json!([
            {"scope": "whatsapp_business_management"},
            {"scope": "whatsapp_business_messaging"}
        ]);
        assert!(!valid_grant(&unscoped, TEST_WABA_ID, now));
        assert_eq!(
            token_status(&unscoped, TEST_WABA_ID, now),
            PreflightStatus::GrantUnverified
        );
        assert_eq!(
            token_status(&base, TEST_WABA_ID, now),
            PreflightStatus::Verified
        );
        let mut wrong_app = base.clone();
        wrong_app["app_id"] = json!("123");
        assert_eq!(
            token_status(&wrong_app, TEST_WABA_ID, now),
            PreflightStatus::TokenUnverified
        );
        let mut messaging_unscoped = base.clone();
        messaging_unscoped["granular_scopes"][1] = json!({"scope": "whatsapp_business_messaging"});
        assert!(!valid_grant(&messaging_unscoped, TEST_WABA_ID, now));
        let mut mixed = base.clone();
        mixed["granular_scopes"][0]["target_ids"] = json!([TEST_WABA_ID, "123"]);
        assert!(!valid_grant(&mixed, TEST_WABA_ID, now));
        let mut numeric = base.clone();
        let id: u64 = TEST_WABA_ID.parse().unwrap();
        numeric["granular_scopes"][0]["target_ids"] = json!([id]);
        numeric["granular_scopes"][1]["target_ids"] = json!([id]);
        assert!(valid_grant(&numeric, TEST_WABA_ID, now));
        let mut missing = base.clone();
        missing.as_object_mut().unwrap().remove("expires_at");
        assert!(!valid_grant(&missing, TEST_WABA_ID, now));
    }

    #[test]
    fn template_readback_requires_exact_submitted_id_and_content() {
        let template = json!({
            "id":"100123",
            "name":TEST_TEMPLATE,
            "language":"en_US",
            "category":"UTILITY",
            "status":"PENDING",
            "components":[{"type":"BODY","text":TEST_TEMPLATE_BODY}]
        });
        let fixture = json!({"data":[template.clone()],"paging":{"cursors":{"after":"cursor"}}});
        assert_eq!(
            matching_template_status(&fixture, "100123"),
            Some("PENDING")
        );
        assert_eq!(matching_template_status(&fixture, "100124"), None);
        assert_eq!(matching_template_status(&fixture, "100123/other"), None);
        for (field, invalid) in [
            ("id", json!(100123)),
            ("name", json!("different_template")),
            ("language", json!("en_GB")),
            ("category", json!("MARKETING")),
            ("status", json!("UNRECOGNIZED")),
            (
                "components",
                json!([{"type":"BODY","text":"other content"}]),
            ),
            (
                "components",
                json!([
                    {"type":"BODY","text":TEST_TEMPLATE_BODY},
                    {"type":"FOOTER","text":"unexpected"}
                ]),
            ),
        ] {
            let mut different = template.clone();
            different[field] = invalid;
            assert_eq!(
                matching_template_status(&json!({"data":[different]}), "100123"),
                None
            );
        }
        for malformed in [
            json!({"data":[]}),
            json!({"data":[template.clone(),template.clone()]}),
            json!({"data":[template.clone()],"paging":{"next":"opaque"}}),
            json!({"data":[template.clone()],"paging":{"previous":"opaque"}}),
            json!({"data":[template.clone()],"paging":null}),
        ] {
            assert_eq!(matching_template_status(&malformed, "100123"), None);
        }
        let mut rejected = template;
        rejected["status"] = json!("REJECTED");
        // Verified existence is not an approved template or approved app.
        assert_eq!(
            matching_template_status(&json!({"data":[rejected]}), "100123"),
            Some("REJECTED")
        );
    }

    #[test]
    fn payload_has_no_user_provided_content() {
        let payload = ReviewAction::SendTest.payload("15550001111");
        assert_eq!(payload["template"]["name"], "hello_world");
        assert_eq!(payload["to"], "15550001111");
        let template = ReviewAction::CreateTemplate.payload("15550001111");
        assert_eq!(template["name"], TEST_TEMPLATE);
        assert!(template.get("to").is_none());
    }
}
