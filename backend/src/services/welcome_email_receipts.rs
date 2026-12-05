//! Redacted Resend receipts for the plant owner welcome message.
use crate::{error::AppError, services::email_service::OWNER_WELCOME_SUBJECT, state::AppState};
use axum::{
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode},
};
use base64::{engine::general_purpose::STANDARD, Engine};
use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use serde::Deserialize;
use sha2::Sha256;
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

#[derive(Deserialize)]
struct Event {
    created_at: DateTime<Utc>,
    data: Message,
}

#[derive(Deserialize)]
struct Message {
    email_id: Uuid,
    subject: String,
}

fn verify<'a>(
    headers: &'a HeaderMap,
    body: &[u8],
    secret: &str,
    now: i64,
) -> Result<&'a str, AppError> {
    let invalid = || AppError::Unauthorized("Invalid email receipt signature".into());
    let header = |name| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .ok_or_else(invalid)
    };
    let event_id = header("svix-id")?;
    if event_id.is_empty()
        || event_id.len() > 128
        || !event_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(invalid());
    }
    let timestamp = header("svix-timestamp")?;
    let seconds: i64 = timestamp.parse().map_err(|_| invalid())?;
    if seconds.abs_diff(now) > 300 {
        return Err(invalid());
    }
    let key = secret
        .strip_prefix("whsec_")
        .and_then(|value| STANDARD.decode(value).ok())
        .filter(|value| value.len() >= 16)
        .ok_or_else(invalid)?;
    let mut mac = Hmac::<Sha256>::new_from_slice(&key).map_err(|_| invalid())?;
    mac.update(event_id.as_bytes());
    mac.update(b".");
    mac.update(timestamp.as_bytes());
    mac.update(b".");
    mac.update(body);
    let authorized = header("svix-signature")?
        .split_ascii_whitespace()
        .filter_map(|entry| entry.strip_prefix("v1,"))
        .filter_map(|entry| STANDARD.decode(entry).ok())
        .any(|tag| mac.clone().verify_slice(&tag).is_ok());
    if authorized {
        Ok(event_id)
    } else {
        Err(invalid())
    }
}

pub async fn receive(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<StatusCode, AppError> {
    if std::env::var("PLANT_OWNER_WELCOME_RESEND_WEBHOOK_ENABLED").as_deref() != Ok("true") {
        return Err(AppError::NotFound("Email receipts are disabled".into()));
    }
    let secret = std::env::var("PLANT_OWNER_WELCOME_RESEND_WEBHOOK_SECRET")
        .ok()
        .filter(|secret| !secret.is_empty())
        .ok_or_else(|| AppError::NotFound("Email receipts are disabled".into()))?;
    let event_id = verify(&headers, &body, &secret, Utc::now().timestamp())?;
    let envelope: serde_json::Value = serde_json::from_slice(&body)
        .map_err(|_| AppError::BadRequest("Invalid email receipt".into()))?;
    let kind = match envelope["type"].as_str() {
        Some("email.delivered") => "delivered",
        Some("email.bounced") => "bounced",
        _ => return Ok(StatusCode::NO_CONTENT),
    };
    let event: Event = serde_json::from_value(envelope)
        .map_err(|_| AppError::BadRequest("Invalid email receipt".into()))?;
    if event.data.subject != OWNER_WELCOME_SUBJECT {
        return Ok(StatusCode::NO_CONTENT);
    }
    let mut tx = state.db.begin().await?;
    lock_message(&mut tx, event.data.email_id).await?;
    sqlx::query(
        "INSERT INTO plant_owner_welcome_email_receipts
         (event_id,provider_email_id,event_type,occurred_at)
         VALUES ($1,$2,$3,$4) ON CONFLICT (event_id) DO NOTHING",
    )
    .bind(event_id)
    .bind(event.data.email_id)
    .bind(kind)
    .bind(event.created_at)
    .execute(&mut *tx)
    .await?;
    apply(&mut tx, event.data.email_id).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// The send response and an early callback may arrive in either order. Both
// paths serialize by provider message ID and reconcile before committing.
pub(super) async fn lock_message(
    tx: &mut Transaction<'_, Postgres>,
    id: Uuid,
) -> Result<(), AppError> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(format!("resend-welcome/{id}"))
        .execute(&mut **tx)
        .await?;
    Ok(())
}

pub(super) async fn apply(tx: &mut Transaction<'_, Postgres>, id: Uuid) -> Result<(), AppError> {
    sqlx::query(
        "WITH latest AS (
             SELECT event_type FROM plant_owner_welcome_email_receipts
             WHERE provider_email_id=$1
             ORDER BY occurred_at DESC, (event_type='bounced') DESC, event_id DESC
             LIMIT 1
         )
         UPDATE plant_owner_welcome_deliveries d
         SET status=CASE WHEN latest.event_type='delivered' THEN 'DELIVERED' ELSE 'FAILED' END,
             last_error=CASE WHEN latest.event_type='bounced' THEN 'provider_reported_bounce' END
         FROM latest
         WHERE d.channel='email' AND d.provider_id=$2
           AND (d.status IN ('ACCEPTED','DELIVERED')
                OR (d.status='FAILED' AND d.last_error='provider_reported_bounce'))",
    )
    .bind(id)
    .bind(id.to_string())
    .execute(&mut **tx)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signature_covers_event_id_timestamp_and_raw_body() {
        let key = [42; 32];
        let secret = format!("whsec_{}", STANDARD.encode(key));
        let mut mac = Hmac::<Sha256>::new_from_slice(&key).unwrap();
        mac.update(b"msg_fixture.1700000000.{\"fixture\":true}");
        let signature = format!("v1,{}", STANDARD.encode(mac.finalize().into_bytes()));
        let mut headers = HeaderMap::new();
        headers.insert("svix-id", "msg_fixture".parse().unwrap());
        headers.insert("svix-timestamp", "1700000000".parse().unwrap());
        headers.insert("svix-signature", signature.parse().unwrap());
        let body = br#"{"fixture":true}"#;
        assert_eq!(
            verify(&headers, body, &secret, 1_700_000_000).unwrap(),
            "msg_fixture"
        );
        assert!(verify(&headers, b"{}", &secret, 1_700_000_000).is_err());
        assert!(verify(&headers, body, &secret, 1_700_000_301).is_err());
        headers.insert("svix-id", "msg_other".parse().unwrap());
        assert!(verify(&headers, body, &secret, 1_700_000_000).is_err());
    }

    #[sqlx::test]
    async fn early_receipt_and_older_delivery_cannot_mask_a_bounce(db: sqlx::PgPool) {
        let owner: Uuid = sqlx::query_scalar(
            "INSERT INTO users(phone,hashed_password,full_name,role)
             VALUES('receipt-fixture','unused','Receipt Fixture','owner') RETURNING id",
        )
        .fetch_one(&db)
        .await
        .unwrap();
        let request: Uuid = sqlx::query_scalar(
            "INSERT INTO plant_listing_requests(name,address,lat,lng,status)
             VALUES('Receipt Fixture','Fixture',0,0,'APPROVED') RETURNING id",
        )
        .fetch_one(&db)
        .await
        .unwrap();
        let id = Uuid::new_v4();
        let mut tx = db.begin().await.unwrap();
        lock_message(&mut tx, id).await.unwrap();
        sqlx::query(
            "INSERT INTO plant_owner_welcome_email_receipts
             (event_id,provider_email_id,event_type,occurred_at)
             VALUES ('msg_bounce',$1,'bounced','2026-12-05 00:01:00Z')",
        )
        .bind(id)
        .execute(&mut *tx)
        .await
        .unwrap();
        apply(&mut tx, id).await.unwrap();
        tx.commit().await.unwrap();

        sqlx::query(
            "INSERT INTO plant_owner_welcome_deliveries
             (request_id,channel,owner_id,status,provider_id)
             VALUES ($1,'email',$2,'ACCEPTED',$3),($1,'whatsapp',$2,'ACCEPTED',$3)",
        )
        .bind(request)
        .bind(owner)
        .bind(id.to_string())
        .execute(&db)
        .await
        .unwrap();

        let mut tx = db.begin().await.unwrap();
        lock_message(&mut tx, id).await.unwrap();
        sqlx::query(
            "INSERT INTO plant_owner_welcome_email_receipts
             (event_id,provider_email_id,event_type,occurred_at)
             VALUES ('msg_delivery',$1,'delivered','2026-12-05 00:00:00Z')
             ON CONFLICT(event_id) DO NOTHING",
        )
        .bind(id)
        .execute(&mut *tx)
        .await
        .unwrap();
        apply(&mut tx, id).await.unwrap();
        tx.commit().await.unwrap();

        let states: Vec<(String, String, Option<String>)> = sqlx::query_as(
            "SELECT channel,status,last_error FROM plant_owner_welcome_deliveries
             WHERE request_id=$1 ORDER BY channel",
        )
        .bind(request)
        .fetch_all(&db)
        .await
        .unwrap();
        assert_eq!(
            states,
            vec![
                (
                    "email".into(),
                    "FAILED".into(),
                    Some("provider_reported_bounce".into())
                ),
                ("whatsapp".into(), "ACCEPTED".into(), None),
            ],
        );
    }
}
