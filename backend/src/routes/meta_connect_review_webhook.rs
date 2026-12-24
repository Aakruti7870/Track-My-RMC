//! Dedicated App Review test receipts. No client inbound messages or production OTP.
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
    AppError::Forbidden("Meta Connect test webhook is disabled or unconfigured".into())
}

fn settings() -> Result<(Settings, String), AppError> {
    if std::env::var("META_CONNECT_REVIEW_WEBHOOK_ENABLED").as_deref() != Ok("true") {
        return Err(not_enabled());
    }
    let cfg = Settings::load()?;
    let verify =
        std::env::var("META_CONNECT_REVIEW_WEBHOOK_VERIFY_TOKEN").map_err(|_| not_enabled())?;
    if !(32..=256).contains(&verify.len()) || !verify.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(not_enabled());
    }
    Ok((cfg, verify))
}

pub async fn verify(Query(query): Query<Verification>) -> Result<String, AppError> {
    let (_, expected) = settings()?;
    if query.mode != "subscribe"
        || !bool::from(expected.as_bytes().ct_eq(query.token.as_bytes()))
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
    let (cfg, _) = settings()?;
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
    let receipts = extract_receipts(&payload, &cfg.waba, &cfg.phone, &cfg.recipient);
    if receipts.is_empty() {
        // Deliberately discard unknown WABAs, inbound content and non-test events.
        return Ok(StatusCode::OK);
    }
    persist_receipts(&state.db, &cfg.waba, &cfg.phone, receipts).await?;
    Ok(StatusCode::OK)
}

async fn persist_receipts(
    db: &sqlx::PgPool,
    waba: &str,
    phone: &str,
    receipts: Vec<Receipt>,
) -> Result<(), sqlx::Error> {
    let mut tx = db.begin().await?;
    for receipt in receipts {
        // Only a locally initiated test attempt can be recorded. An accepted
        // provider message ID, when known, must also agree. Deduplicate retries.
        // Integer epoch comparisons avoid timestamp overflow on malformed events.
        sqlx::query(
            "INSERT INTO meta_connect_review_receipts
                 (attempt_id,message_id,status,provider_timestamp)
             SELECT attempt_id,$2,$3,$4 FROM meta_connect_review_sends
             WHERE attempt_id=$1 AND waba_id=$5 AND phone_number_id=$6
               AND (message_id IS NULL OR message_id=$2)
               AND created_at>now()-interval '7 days'
               AND $4>=extract(epoch FROM created_at)::bigint-300
               AND $4<=extract(epoch FROM now())::bigint+300
             ON CONFLICT (attempt_id,message_id,status) DO NOTHING",
        )
        .bind(receipt.attempt)
        .bind(receipt.message_id)
        .bind(receipt.status)
        .bind(receipt.provider_timestamp)
        .bind(waba)
        .bind(phone)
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
        sqlx::query(
            "UPDATE meta_connect_review_sends SET message_id='wamid.demo' WHERE attempt_id=$1",
        )
        .bind(attempt)
        .execute(&db)
        .await
        .unwrap();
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
