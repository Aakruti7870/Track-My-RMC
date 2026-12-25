//! Dedicated Connect webhook. Test receipts and unassigned hosted account events only.
use super::meta_connect::APP_ID;
use super::meta_connect_review::{digits_only, Settings, TEST_DISPLAY_NUMBER};
use crate::{error::AppError, state::AppState};
use axum::{
    body::Bytes,
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
};
use hmac::{Hmac, Mac};
use serde::Deserialize;
use serde_json::Value;
use sha2::Sha256;
use subtle::ConstantTimeEq;
use uuid::Uuid;

const MAX_RECEIPTS: usize = 1000;
const MAX_HOSTED_EVENTS: usize = 1000;
const PRUNE_HOSTED_EVENTS: &str =
    "DELETE FROM meta_connect_hosted_events WHERE received_at<now()-interval '7 days'
         OR provider_timestamp<extract(epoch FROM now()-interval '7 days')::bigint";
const PRUNE_REVIEW_SENDS: &str =
    "DELETE FROM meta_connect_review_sends WHERE created_at<now()-interval '7 days'";

/// Run only when explicitly enabled for the Connect environment.
pub fn spawn_retention_worker(db: sqlx::PgPool) {
    if std::env::var("META_CONNECT_RETENTION_ENABLED").as_deref() != Ok("true") {
        return;
    }
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(3600));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            interval.tick().await;
            if purge_expired_evidence(&db).await.is_err() {
                tracing::warn!("Meta Connect evidence cleanup failed");
            }
        }
    });
}

async fn purge_expired_evidence(db: &sqlx::PgPool) -> Result<(), sqlx::Error> {
    let mut tx = db.begin().await?;
    sqlx::query(PRUNE_HOSTED_EVENTS).execute(&mut *tx).await?;
    // The attempt foreign key cascades deletion to its signed receipts.
    sqlx::query(PRUNE_REVIEW_SENDS).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

#[derive(Deserialize)]
pub struct Verification {
    #[serde(rename = "hub.mode")]
    mode: String,
    #[serde(rename = "hub.verify_token")]
    token: String,
    #[serde(rename = "hub.challenge")]
    challenge: String,
}

fn not_enabled() -> AppError {
    AppError::Forbidden("Meta Connect webhook is disabled or unconfigured".into())
}

struct WebhookSettings {
    secret: String,
    verify: String,
    review: Option<Settings>,
    hosted: bool,
}

fn settings() -> Result<WebhookSettings, AppError> {
    let review_enabled =
        std::env::var("META_CONNECT_REVIEW_WEBHOOK_ENABLED").as_deref() == Ok("true");
    let hosted = std::env::var("META_CONNECT_HOSTED_WEBHOOK_ENABLED").as_deref() == Ok("true")
        && std::env::var("META_CONNECT_PILOT_ENABLED").as_deref() == Ok("true");
    if !review_enabled && !hosted {
        return Err(not_enabled());
    }
    let review = if review_enabled {
        Some(Settings::load()?)
    } else {
        None
    };
    let secret = std::env::var("META_CONNECT_APP_SECRET").map_err(|_| not_enabled())?;
    let verify =
        std::env::var("META_CONNECT_REVIEW_WEBHOOK_VERIFY_TOKEN").map_err(|_| not_enabled())?;
    if secret.len() < 16
        || !(32..=256).contains(&verify.len())
        || !verify.bytes().all(|b| b.is_ascii_graphic())
    {
        return Err(not_enabled());
    }
    Ok(WebhookSettings {
        secret,
        verify,
        review,
        hosted,
    })
}

pub async fn verify(Query(query): Query<Verification>) -> Result<String, AppError> {
    let cfg = settings()?;
    if query.mode != "subscribe"
        || !bool::from(cfg.verify.as_bytes().ct_eq(query.token.as_bytes()))
        || query.challenge.is_empty()
        || query.challenge.len() > 128
        || !query.challenge.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(AppError::Forbidden("Invalid webhook verification".into()));
    }
    Ok(query.challenge)
}

fn signature_valid(secret: &str, header: &str, raw: &[u8]) -> bool {
    let Some(encoded) = header.strip_prefix("sha256=") else {
        return false;
    };
    if encoded.len() != 64 {
        return false;
    }
    let Ok(signature) = hex::decode(encoded) else {
        return false;
    };
    let Ok(mut mac) = <Hmac<Sha256> as Mac>::new_from_slice(secret.as_bytes()) else {
        return false;
    };
    mac.update(raw);
    mac.verify_slice(&signature).is_ok()
}

pub(super) fn valid_message_id(id: &str) -> bool {
    id.starts_with("wamid.")
        && (7..=512).contains(&id.len())
        && id.bytes().all(|byte| byte.is_ascii_graphic())
}

#[derive(Debug, PartialEq, Eq)]
struct Receipt {
    attempt: Uuid,
    message_id: String,
    status: String,
    provider_timestamp: i64,
}

fn extract_receipts(payload: &Value, waba: &str, phone: &str, recipient: &str) -> Vec<Receipt> {
    let mut result = Vec::new();
    if payload["object"].as_str() != Some("whatsapp_business_account") {
        return result;
    }
    let Some(entries) = payload["entry"].as_array() else {
        return result;
    };
    for entry in entries {
        if entry["id"].as_str() != Some(waba) {
            continue;
        }
        let Some(changes) = entry["changes"].as_array() else {
            continue;
        };
        for change in changes {
            let value = &change["value"];
            if change["field"].as_str() != Some("messages")
                || value["messaging_product"].as_str() != Some("whatsapp")
                || value["metadata"]["phone_number_id"].as_str() != Some(phone)
                || !value["metadata"]["display_phone_number"]
                    .as_str()
                    .is_some_and(|n| digits_only(n) == TEST_DISPLAY_NUMBER)
            {
                continue;
            }
            let Some(statuses) = value["statuses"].as_array() else {
                continue;
            };
            for event in statuses {
                if event["recipient_id"].as_str() != Some(recipient)
                    || event["recipient_type"].as_str() == Some("group")
                {
                    continue;
                }
                let (Some(callback), Some(message), Some(status), Some(timestamp)) = (
                    event["biz_opaque_callback_data"].as_str(),
                    event["id"].as_str(),
                    event["status"].as_str(),
                    event["timestamp"].as_str(),
                ) else {
                    continue;
                };
                let Ok(attempt) = Uuid::parse_str(callback) else {
                    continue;
                };
                let Ok(provider_timestamp) = timestamp.parse::<i64>() else {
                    continue;
                };
                if !valid_message_id(message)
                    || !matches!(status, "sent" | "delivered" | "read" | "failed")
                    || provider_timestamp <= 0
                {
                    continue;
                }
                if result.len() == MAX_RECEIPTS {
                    return result;
                }
                result.push(Receipt {
                    attempt,
                    message_id: message.to_owned(),
                    status: status.to_owned(),
                    provider_timestamp,
                });
            }
        }
    }
    result
}

pub async fn receive(
    State(state): State<AppState>,
    headers: HeaderMap,
    raw: Bytes,
) -> Result<StatusCode, AppError> {
    let cfg = settings()?;
    let all_signatures = headers.get_all("x-hub-signature-256");
    let mut signatures = all_signatures.iter();
    let signature = signatures.next().and_then(|value| value.to_str().ok());
    if signatures.next().is_some()
        || !signature.is_some_and(|header| signature_valid(&cfg.secret, header, &raw))
    {
        return Err(AppError::Unauthorized(
            "Invalid Meta webhook signature".into(),
        ));
    }
    let payload: Value = serde_json::from_slice(&raw)
        .map_err(|_| AppError::BadRequest("Invalid Meta webhook JSON".into()))?;
    if let Some(review) = cfg.review {
        let receipts = extract_receipts(&payload, &review.waba, &review.phone, &review.recipient);
        if !receipts.is_empty() {
            persist_receipts(&state.db, &review.waba, &review.phone, receipts).await?;
        }
    }
    if cfg.hosted {
        let events = extract_hosted_events(&payload);
        if !events.is_empty() {
            persist_hosted_events(&state.db, events).await?;
        }
    }
    // No inbound customer conversation data or automatic tenant binding.
    Ok(StatusCode::OK)
}

// Accept the provider response and reconcile early signed receipts in the
// same transaction as the caller's acceptance audit. A receipt cannot bind
// an attempt to a message ID on its own.
pub(super) async fn bind_accepted_message(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    attempt: Uuid,
    message: &str,
) -> Result<bool, sqlx::Error> {
    let updated = sqlx::query(
        "UPDATE meta_connect_review_sends SET message_id=$2
         WHERE attempt_id=$1 AND message_id IS NULL",
    )
    .bind(attempt)
    .bind(message)
    .execute(&mut **tx)
    .await?;
    if updated.rows_affected() != 1 {
        return Ok(false);
    }
    sqlx::query(
        "DELETE FROM meta_connect_review_receipts
         WHERE attempt_id=$1 AND message_id<>$2",
    )
    .bind(attempt)
    .bind(message)
    .execute(&mut **tx)
    .await?;
    Ok(true)
}

async fn persist_receipt(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    waba: &str,
    phone: &str,
    receipt: Receipt,
) -> Result<(), sqlx::Error> {
    // Lock the locally initiated attempt and recheck its message ID. Without
    // the row lock, a concurrent provider acceptance could bind another ID
    // while this INSERT uses a snapshot of the still-unbound attempt.
    // Integer epoch comparisons avoid timestamp overflow on malformed events.
    sqlx::query(
        "INSERT INTO meta_connect_review_receipts
             (attempt_id,message_id,status,provider_timestamp)
         SELECT s.attempt_id,$2,$3,$4 FROM meta_connect_review_sends s
         WHERE s.attempt_id=$1 AND s.waba_id=$5 AND s.phone_number_id=$6
           AND (s.message_id IS NULL OR s.message_id=$2)
           AND s.created_at>now()-interval '7 days'
           AND $4>=extract(epoch FROM s.created_at)::bigint-300
           AND $4<=extract(epoch FROM now())::bigint+300
         FOR UPDATE OF s
         ON CONFLICT (attempt_id,message_id,status) DO NOTHING",
    )
    .bind(receipt.attempt)
    .bind(receipt.message_id)
    .bind(receipt.status)
    .bind(receipt.provider_timestamp)
    .bind(waba)
    .bind(phone)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn persist_receipts(
    db: &sqlx::PgPool,
    waba: &str,
    phone: &str,
    mut receipts: Vec<Receipt>,
) -> Result<(), sqlx::Error> {
    let mut tx = db.begin().await?;
    // Overlapping webhook batches must acquire attempt locks in one order.
    receipts.sort_by_key(|receipt| receipt.attempt);
    for receipt in receipts {
        persist_receipt(&mut tx, waba, phone, receipt).await?;
    }
    tx.commit().await?;
    Ok(())
}

// Meta Hosted ES returns PARTNER_ADDED through account_update, not an SDK code.
// Removal/uninstall notifications are retained as separate evidence, never as
// tenant bindings or authorization decisions. No authenticated plant/session
// identifier is included in the documented events.
#[derive(Debug, PartialEq, Eq)]
struct HostedEvent {
    kind: &'static str,
    waba: String,
    portfolio: String,
    provider_timestamp: i64,
}

fn valid_asset_id(value: &str) -> bool {
    !value.is_empty() && value.len() <= 32 && value.bytes().all(|b| b.is_ascii_digit())
}

fn extract_hosted_events(payload: &Value) -> Vec<HostedEvent> {
    let mut result = Vec::new();
    if payload["object"].as_str() != Some("whatsapp_business_account") {
        return result;
    }
    let Some(entries) = payload["entry"].as_array() else {
        return result;
    };
    for entry in entries {
        let (Some(entry_id), Some(timestamp), Some(changes)) = (
            entry["id"].as_str(),
            entry["time"].as_i64(),
            entry["changes"].as_array(),
        ) else {
            continue;
        };
        if !valid_asset_id(entry_id) || timestamp <= 0 {
            continue;
        }
        for change in changes {
            let value = &change["value"];
            if change["field"].as_str() != Some("account_update") {
                continue;
            }
            // The app-specific event must explicitly identify this Connect app.
            // A portfolio-level removal is evidence of an unshare, not proof
            // that a particular verified tenant grant has been revoked.
            let kind = match value["event"].as_str() {
                Some("PARTNER_ADDED") => "PARTNER_ADDED",
                Some("PARTNER_REMOVED") => "PARTNER_REMOVED",
                Some("PARTNER_APP_UNINSTALLED")
                    if value["waba_info"]["partner_app_id"].as_str() == Some(APP_ID) =>
                {
                    "PARTNER_APP_UNINSTALLED"
                }
                _ => continue,
            };
            let (Some(waba), Some(portfolio)) = (
                value["waba_info"]["waba_id"].as_str(),
                value["waba_info"]["owner_business_id"].as_str(),
            ) else {
                continue;
            };
            // Hosted ES explicitly identifies the customer WABA in waba_info.
            // Meta's PARTNER_ADDED example can have a different outer entry ID.
            // This unassigned event is never treated as a verified tenant binding.
            if !valid_asset_id(waba) || !valid_asset_id(portfolio) {
                continue;
            }
            if result.len() == MAX_HOSTED_EVENTS {
                return result;
            }
            result.push(HostedEvent {
                kind,
                waba: waba.to_owned(),
                portfolio: portfolio.to_owned(),
                provider_timestamp: timestamp,
            });
        }
    }
    result
}

async fn persist_hosted_events(
    db: &sqlx::PgPool,
    events: Vec<HostedEvent>,
) -> Result<(), sqlx::Error> {
    let mut tx = db.begin().await?;
    // The inbox is deliberately unassigned. Capturing an event is not proof
    // of the TrackMyRMC plant owner's identity. Never fetch tokens here.
    sqlx::query(PRUNE_HOSTED_EVENTS).execute(&mut *tx).await?;
    for event in events {
        sqlx::query(
            "INSERT INTO meta_connect_hosted_events
                 (waba_id,owner_business_id,provider_timestamp,event_kind)
             SELECT $1,$2,$3,$4
             WHERE $3>=extract(epoch FROM now()-interval '7 days')::bigint
               AND $3<=extract(epoch FROM now())::bigint+300
             ON CONFLICT (waba_id,owner_business_id,provider_timestamp,event_kind) DO NOTHING",
        )
        .bind(event.waba)
        .bind(event.portfolio)
        .bind(event.provider_timestamp)
        .bind(event.kind)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture() -> Value {
        json!({
            "object":"whatsapp_business_account",
            "entry":[{"id":"123","changes":[{"field":"messages","value":{
                "messaging_product":"whatsapp",
                "metadata":{"phone_number_id":"456","display_phone_number":"+1 (555) 647-3430"},
                "statuses":[{"id":"wamid.demo","status":"delivered","timestamp":"1760000000",
                    "recipient_id":"15550001111","biz_opaque_callback_data":"c6ea3150-f8ac-432b-b829-70a103bba68d"}]
            }}]}]
        })
    }

    #[test]
    fn verifies_exact_raw_bytes_with_app_secret() {
        let raw = b"{\"test\":true}";
        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(b"test-secret").unwrap();
        mac.update(raw);
        let header = format!("sha256={}", hex::encode(mac.finalize().into_bytes()));
        assert!(signature_valid("test-secret", &header, raw));
        assert!(!signature_valid("wrong-secret", &header, raw));
        assert!(!signature_valid("test-secret", &header, b"{}"));
        assert!(!signature_valid("test-secret", "sha256=bad", raw));
    }

    #[test]
    fn accepts_only_the_configured_test_assets_and_recipient() {
        let payload = fixture();
        let rows = extract_receipts(&payload, "123", "456", "15550001111");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].status, "delivered");
        assert!(extract_receipts(&payload, "321", "456", "15550001111").is_empty());
        assert!(extract_receipts(&payload, "123", "654", "15550001111").is_empty());
        assert!(extract_receipts(&payload, "123", "456", "19990001111").is_empty());
        let mut wrong_display = payload.clone();
        wrong_display["entry"][0]["changes"][0]["value"]["metadata"]["display_phone_number"] =
            json!("15550000000");
        assert!(extract_receipts(&wrong_display, "123", "456", "15550001111").is_empty());
    }

    #[test]
    fn requires_correlation_and_known_status() {
        let mut payload = fixture();
        payload["entry"][0]["changes"][0]["value"]["statuses"][0]["biz_opaque_callback_data"] =
            Value::Null;
        assert!(extract_receipts(&payload, "123", "456", "15550001111").is_empty());
        let mut payload = fixture();
        payload["entry"][0]["changes"][0]["value"]["statuses"][0]["status"] = json!("unknown");
        assert!(extract_receipts(&payload, "123", "456", "15550001111").is_empty());
    }

    fn hosted_fixture(timestamp: i64) -> Value {
        json!({
            "object":"whatsapp_business_account",
            "entry":[{"id":"456","time":timestamp,"changes":[{"field":"account_update","value":{
                "event":"PARTNER_ADDED","waba_info":{"waba_id":"123","owner_business_id":"789"}
            }}]}]
        })
    }

    #[test]
    fn hosted_events_use_documented_customer_asset_ids_not_outer_entry() {
        let payload = hosted_fixture(1760000000);
        assert_eq!(
            extract_hosted_events(&payload),
            vec![HostedEvent {
                kind: "PARTNER_ADDED",
                waba: "123".into(),
                portfolio: "789".into(),
                provider_timestamp: 1760000000,
            }]
        );
        // Both equal and distinct outer IDs are supported; the captured ID
        // always comes from waba_info, not the outer delivery envelope.
        let mut matching = payload.clone();
        matching["entry"][0]["id"] = json!("123");
        assert_eq!(
            extract_hosted_events(&matching),
            extract_hosted_events(&payload)
        );
        let mut solution = payload.clone();
        solution["entry"][0]["changes"][0]["value"]["waba_info"]["solution_id"] = json!("987");
        solution["entry"][0]["changes"][0]["value"]["waba_info"]["solution_partner_business_ids"] =
            json!(["456", "987"]);
        assert_eq!(
            extract_hosted_events(&solution),
            extract_hosted_events(&payload)
        );
        let mut wrong = payload.clone();
        wrong["entry"][0]["changes"][0]["value"]["waba_info"]["waba_id"] = json!("123/other");
        assert!(extract_hosted_events(&wrong).is_empty());
        let mut wrong = payload.clone();
        wrong["entry"][0]["id"] = json!("invalid");
        assert!(extract_hosted_events(&wrong).is_empty());
        let mut wrong = payload.clone();
        wrong["entry"][0]["changes"][0]["value"]["waba_info"]["owner_business_id"] =
            json!("789/other");
        assert!(extract_hosted_events(&wrong).is_empty());
        let mut wrong = payload;
        wrong["entry"][0]["changes"][0]["value"]["event"] = json!("PARTNER_APP_INSTALLED");
        assert!(extract_hosted_events(&wrong).is_empty());
        assert!(extract_hosted_events(&hosted_fixture(-1)).is_empty());
        assert!(extract_hosted_events(&fixture()).is_empty());
    }

    #[test]
    fn captures_removal_and_only_this_apps_uninstall_as_unassigned_evidence() {
        let mut payload = hosted_fixture(1760000000);
        payload["entry"][0]["changes"][0]["value"]["event"] = json!("PARTNER_REMOVED");
        assert_eq!(
            extract_hosted_events(&payload),
            vec![HostedEvent {
                kind: "PARTNER_REMOVED",
                waba: "123".into(),
                portfolio: "789".into(),
                provider_timestamp: 1760000000,
            }]
        );
        let value = &mut payload["entry"][0]["changes"][0]["value"];
        value["event"] = json!("PARTNER_APP_UNINSTALLED");
        assert!(extract_hosted_events(&payload).is_empty());
        payload["entry"][0]["changes"][0]["value"]["waba_info"]["partner_app_id"] = json!("987");
        assert!(extract_hosted_events(&payload).is_empty());
        payload["entry"][0]["changes"][0]["value"]["waba_info"]["partner_app_id"] = json!(APP_ID);
        assert_eq!(
            extract_hosted_events(&payload),
            vec![HostedEvent {
                kind: "PARTNER_APP_UNINSTALLED",
                waba: "123".into(),
                portfolio: "789".into(),
                provider_timestamp: 1760000000,
            }]
        );
        payload["entry"][0]["changes"][0]["value"]["waba_info"]["owner_business_id"] = Value::Null;
        assert!(extract_hosted_events(&payload).is_empty());
    }

    #[sqlx::test]
    async fn hosted_inbox_preserves_conflicting_transitions_without_creating_a_grant(
        db: sqlx::PgPool,
    ) {
        let now: i64 = sqlx::query_scalar("SELECT extract(epoch FROM now())::bigint")
            .fetch_one(&db)
            .await
            .unwrap();
        // Same-second events and out-of-order arrival must not overwrite a
        // removal or uninstall. Retries of the same kind remain idempotent.
        for kind in [
            "PARTNER_REMOVED",
            "PARTNER_ADDED",
            "PARTNER_APP_UNINSTALLED",
            "PARTNER_REMOVED",
            "PARTNER_APP_UNINSTALLED",
        ] {
            let mut payload = hosted_fixture(now);
            let value = &mut payload["entry"][0]["changes"][0]["value"];
            value["event"] = json!(kind);
            if kind == "PARTNER_APP_UNINSTALLED" {
                value["waba_info"]["partner_app_id"] = json!(APP_ID);
            }
            persist_hosted_events(&db, extract_hosted_events(&payload))
                .await
                .unwrap();
        }
        let kinds: Vec<String> = sqlx::query_scalar(
            "SELECT event_kind FROM meta_connect_hosted_events
             WHERE waba_id='123' AND owner_business_id='789' ORDER BY event_kind",
        )
        .fetch_all(&db)
        .await
        .unwrap();
        assert_eq!(
            kinds,
            vec![
                "PARTNER_ADDED".to_owned(),
                "PARTNER_APP_UNINSTALLED".to_owned(),
                "PARTNER_REMOVED".to_owned(),
            ]
        );
        let pilots: i64 = sqlx::query_scalar("SELECT count(*) FROM meta_connect_pilots")
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(pilots, 0);
    }

    #[sqlx::test]
    async fn hosted_inbox_is_unassigned_recent_and_deduplicated(db: sqlx::PgPool) {
        let now: i64 = sqlx::query_scalar("SELECT extract(epoch FROM now())::bigint")
            .fetch_one(&db)
            .await
            .unwrap();
        for timestamp in [now, now, now - 8 * 86400, now + 600] {
            persist_hosted_events(&db, extract_hosted_events(&hosted_fixture(timestamp)))
                .await
                .unwrap();
        }
        let events: i64 = sqlx::query_scalar("SELECT count(*) FROM meta_connect_hosted_events")
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(events, 1);
        let captured: (String, String) =
            sqlx::query_as("SELECT waba_id,owner_business_id FROM meta_connect_hosted_events")
                .fetch_one(&db)
                .await
                .unwrap();
        assert_eq!(captured, ("123".to_owned(), "789".to_owned()));
        let pilots: i64 = sqlx::query_scalar("SELECT count(*) FROM meta_connect_pilots")
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(pilots, 0);
    }

    #[sqlx::test]
    async fn retention_removes_old_evidence_without_new_events(db: sqlx::PgPool) {
        sqlx::query(
            "INSERT INTO meta_connect_hosted_events
                 (waba_id,owner_business_id,provider_timestamp,received_at)
             VALUES ('123','789',extract(epoch FROM now())::bigint,now()-interval '8 days'),
                    ('456','789',extract(epoch FROM now())::bigint,now())",
        )
        .execute(&db)
        .await
        .unwrap();
        for days in [0_i32, 8] {
            let attempt = Uuid::new_v4();
            sqlx::query(
                "INSERT INTO meta_connect_review_sends
                     (attempt_id,waba_id,phone_number_id,message_id,created_at)
                 VALUES ($1,'123','456','wamid.'||$2::integer::text,now()-$2::integer*interval '1 day')",
            )
            .bind(attempt)
            .bind(days)
            .execute(&db)
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO meta_connect_review_receipts
                     (attempt_id,message_id,status,provider_timestamp)
                 SELECT attempt_id,message_id,'delivered',extract(epoch FROM created_at)::bigint
                 FROM meta_connect_review_sends WHERE attempt_id=$1",
            )
            .bind(attempt)
            .execute(&db)
            .await
            .unwrap();
        }

        for _ in 0..2 {
            purge_expired_evidence(&db).await.unwrap();
        }

        let (waba, send, receipt): (String, String, String) = sqlx::query_as(
            "SELECT (SELECT waba_id FROM meta_connect_hosted_events),
                    (SELECT message_id FROM meta_connect_review_sends),
                    (SELECT message_id FROM meta_connect_review_receipts)",
        )
        .fetch_one(&db)
        .await
        .unwrap();
        assert_eq!(waba, "456");
        assert_eq!(send, "wamid.0");
        assert_eq!(receipt, "wamid.0");
    }

    #[sqlx::test]
    async fn persists_only_correlated_recent_attempts_and_deduplicates(db: sqlx::PgPool) {
        let attempt = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO meta_connect_review_sends(attempt_id,waba_id,phone_number_id)
             VALUES($1,'123','456')",
        )
        .bind(attempt)
        .execute(&db)
        .await
        .unwrap();
        let timestamp: i64 = sqlx::query_scalar("SELECT extract(epoch FROM now())::bigint")
            .fetch_one(&db)
            .await
            .unwrap();
        let receipt = |attempt, message: &str, status: &str, provider_timestamp| Receipt {
            attempt,
            message_id: message.into(),
            status: status.into(),
            provider_timestamp,
        };

        // Early status before Graph's response; repeated deliveries are idempotent.
        persist_receipts(
            &db,
            "123",
            "456",
            vec![
                receipt(attempt, "wamid.demo", "delivered", timestamp),
                receipt(attempt, "wamid.demo", "delivered", timestamp),
                receipt(attempt, "wamid.other", "delivered", timestamp),
                receipt(Uuid::new_v4(), "wamid.other", "delivered", timestamp),
                receipt(attempt, "wamid.demo", "sent", timestamp - 600),
            ],
        )
        .await
        .unwrap();
        persist_receipts(
            &db,
            "other",
            "456",
            vec![receipt(attempt, "wamid.demo", "read", timestamp)],
        )
        .await
        .unwrap();
        let mut accepting = db.begin().await.unwrap();
        assert!(bind_accepted_message(&mut accepting, attempt, "wamid.demo")
            .await
            .unwrap());

        // A second transaction sees the formerly unbound attempt, but must
        // wait for the accepting transaction's row lock before inserting.
        // This verifies the actual INSERT path, not just a separate SELECT.
        let mut concurrent_receipt = db.begin().await.unwrap();
        sqlx::query("SET LOCAL lock_timeout='200ms'")
            .execute(&mut *concurrent_receipt)
            .await
            .unwrap();
        let err = persist_receipt(
            &mut concurrent_receipt,
            "123",
            "456",
            receipt(attempt, "wamid.racing", "read", timestamp),
        )
        .await
        .unwrap_err();
        assert_eq!(
            err.as_database_error().and_then(|e| e.code()).as_deref(),
            Some("55P03")
        );
        concurrent_receipt.rollback().await.unwrap();

        // An acceptance that fails before audit commit must not erase
        // evidence or persist the message binding.
        accepting.rollback().await.unwrap();
        let early: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM meta_connect_review_receipts WHERE attempt_id=$1",
        )
        .bind(attempt)
        .fetch_one(&db)
        .await
        .unwrap();
        assert_eq!(early, 2);
        let unbound: bool = sqlx::query_scalar(
            "SELECT message_id IS NULL FROM meta_connect_review_sends WHERE attempt_id=$1",
        )
        .bind(attempt)
        .fetch_one(&db)
        .await
        .unwrap();
        assert!(unbound);

        let mut accepting = db.begin().await.unwrap();
        assert!(bind_accepted_message(&mut accepting, attempt, "wamid.demo")
            .await
            .unwrap());
        assert!(
            !bind_accepted_message(&mut accepting, attempt, "wamid.other")
                .await
                .unwrap()
        );
        accepting.commit().await.unwrap();
        persist_receipts(
            &db,
            "123",
            "456",
            vec![
                receipt(attempt, "wamid.other", "read", timestamp),
                receipt(attempt, "wamid.demo", "read", timestamp + 600),
                receipt(attempt, "wamid.demo", "sent", timestamp),
            ],
        )
        .await
        .unwrap();
        let statuses: Vec<String> =
            sqlx::query_scalar("SELECT status FROM meta_connect_review_receipts ORDER BY status")
                .fetch_all(&db)
                .await
                .unwrap();
        assert_eq!(statuses, vec!["delivered".to_owned(), "sent".to_owned()]);

        sqlx::query("DELETE FROM meta_connect_review_sends WHERE attempt_id=$1")
            .bind(attempt)
            .execute(&db)
            .await
            .unwrap();
        let remaining: i64 =
            sqlx::query_scalar("SELECT count(*) FROM meta_connect_review_receipts")
                .fetch_one(&db)
                .await
                .unwrap();
        assert_eq!(remaining, 0);
    }
}
