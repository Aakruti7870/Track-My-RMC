//! Durable welcome messages for an approved listing and its original owner.
use crate::{
    error::AppError,
    services::{email_service::EmailService, welcome_email_receipts, whatsapp_service},
    state::AppState,
};
use uuid::Uuid;

// A negative provider response may be retried using the original queue identity.
pub(crate) const MANUAL_RETRY: &str = "d.status='FAILED' AND d.last_error='provider_rejected'
    AND d.provider_id IS NULL AND d.attempts BETWEEN 1 AND 5 AND d.available_at<=NOW()
    AND d.first_attempt_at>NOW()-INTERVAL '23 hours' AND p.is_active AND u.is_active
    AND u.role IN ('owner','plant_owner') AND ((d.channel='email' AND lower(u.email)=lr.applicant_email)
             OR (d.channel='whatsapp' AND u.phone=lr.applicant_mobile
                 AND lr.welcome_whatsapp_opt_in_at IS NOT NULL
                 AND NOT EXISTS(SELECT 1 FROM whatsapp_marketing_opt_outs o
                                WHERE o.phone_e164='+'||lr.applicant_mobile)))";

async fn claim(state: &AppState, channel: &str) -> Result<Option<(Uuid, i32, bool)>, AppError> {
    // A worker can stop after the last allowed send and before saving its receipt.
    sqlx::query(
        "UPDATE plant_owner_welcome_deliveries SET status='UNCERTAIN',last_error='provider_outcome_unknown'
         WHERE channel=$1 AND status IN ('PENDING','SENDING') AND attempts>=6 AND available_at<=NOW()",
    )
    .bind(channel)
    .execute(&state.db)
    .await?;
    Ok(sqlx::query_as(
        "WITH due AS (
            SELECT request_id FROM plant_owner_welcome_deliveries
            WHERE channel=$1 AND available_at<=NOW() AND attempts<6
              AND (status='PENDING' OR (channel='email' AND status='SENDING'))
            ORDER BY available_at,request_id LIMIT 1 FOR UPDATE SKIP LOCKED
         )
         UPDATE plant_owner_welcome_deliveries d
         SET status='SENDING', attempts=d.attempts+1,
             available_at=NOW()+INTERVAL '2 minutes',
             first_attempt_at=COALESCE(d.first_attempt_at,NOW())
         FROM due WHERE d.request_id=due.request_id AND d.channel=$1
         RETURNING d.request_id,d.attempts,d.first_attempt_at<=NOW()-INTERVAL '23 hours'",
    )
    .bind(channel)
    .fetch_optional(&state.db)
    .await?)
}

async fn eligible_contact(
    state: &AppState,
    request_id: Uuid,
    channel: &str,
) -> Result<Option<String>, AppError> {
    Ok(sqlx::query_scalar(
        "SELECT CASE d.channel WHEN 'email' THEN r.applicant_email ELSE r.applicant_mobile END
         FROM plant_owner_welcome_deliveries d
         JOIN plant_listing_requests r ON r.id=d.request_id
         JOIN rmc_plants p ON p.id=r.plant_id
         JOIN users u ON u.id=p.owner_id AND u.id=d.owner_id
         WHERE d.request_id=$1 AND d.channel=$2 AND d.status='SENDING'
           AND r.status='APPROVED' AND p.is_active AND u.is_active
           AND u.role IN ('owner','plant_owner')
           AND ((d.channel='email' AND lower(u.email)=r.applicant_email)
             OR (d.channel='whatsapp' AND u.phone=r.applicant_mobile
                 AND r.welcome_whatsapp_opt_in_at IS NOT NULL
                 AND NOT EXISTS (SELECT 1 FROM whatsapp_marketing_opt_outs o
                                 WHERE o.phone_e164='+'||r.applicant_mobile)))",
    )
    .bind(request_id)
    .bind(channel)
    .fetch_optional(&state.db)
    .await?)
}

async fn finish(
    state: &AppState,
    channel: &str,
    request_id: Uuid,
    attempt: i32,
    status: &str,
    provider_id: Option<String>,
    last_error: Option<&str>,
) -> Result<(), AppError> {
    let incoming = provider_id
        .as_deref()
        .filter(|_| channel == "email" && status == "ACCEPTED")
        .and_then(|value| value.parse::<Uuid>().ok());
    let mut tx = state.db.begin().await?;
    if let Some(id) = incoming {
        welcome_email_receipts::lock_message(&mut tx, id).await?;
    }
    sqlx::query(
        "UPDATE plant_owner_welcome_deliveries
         SET status=$4,provider_id=$5,last_error=$6,
             available_at=NOW()+make_interval(secs => $7)
         WHERE request_id=$1 AND channel=$2 AND attempts=$3 AND status='SENDING'",
    )
    .bind(request_id)
    .bind(channel)
    .bind(attempt)
    .bind(status)
    .bind(provider_id)
    .bind(last_error)
    .bind(f64::from(30 * 2_i32.pow(attempt.clamp(1, 6) as u32)))
    .execute(&mut *tx)
    .await?;
    if let Some(id) = incoming {
        welcome_email_receipts::apply(&mut tx, id).await?;
    }
    tx.commit().await?;
    Ok(())
}

pub async fn tick_email(state: &AppState) -> Result<(), AppError> {
    let email = EmailService::new(
        state.config.email_api_key.clone(),
        state.config.email_from_address.clone(),
    );
    if email.validate_config().is_err() {
        return Ok(());
    }
    let Some((id, attempt, expired)) = claim(state, "email").await? else {
        return Ok(());
    };
    // Resend retains an idempotency key for 24 hours.
    let recipient = eligible_contact(state, id, "email").await?;
    let (status, provider_id, last_error) = match (expired, recipient) {
        (true, _) => ("FAILED", None, Some("idempotency_window_expired")),
        (false, None) => ("CANCELLED", None, Some("recipient_ineligible")),
        (false, Some(recipient)) => match email.send_owner_welcome(&recipient, id).await {
            Ok(id) => ("ACCEPTED", Some(id), None),
            Err(code) if code == "provider_rejected" || attempt >= 6 => {
                ("FAILED", None, Some(code))
            }
            Err(code) => ("PENDING", None, Some(code)),
        },
    };
    finish(state, "email", id, attempt, status, provider_id, last_error).await
}

pub async fn tick_whatsapp(state: &AppState) -> Result<(), AppError> {
    sqlx::query(
        "UPDATE plant_owner_welcome_deliveries
         SET status='UNCERTAIN',last_error='provider_outcome_unknown'
         WHERE channel='whatsapp' AND status='SENDING' AND available_at<=NOW()",
    )
    .execute(&state.db)
    .await?;
    let Some(name) = std::env::var("PLANT_OWNER_WELCOME_WHATSAPP_TEMPLATE")
        .ok()
        .filter(|value| {
            !value.is_empty()
                && value.len() <= 120
                && value
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        })
    else {
        return Ok(());
    };
    let pending: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM plant_owner_welcome_deliveries
         WHERE channel='whatsapp' AND status='PENDING' AND available_at<=NOW())",
    )
    .fetch_one(&state.db)
    .await?;
    if !pending {
        return Ok(());
    }
    let language =
        std::env::var("PLANT_OWNER_WELCOME_WHATSAPP_LOCALE").unwrap_or_else(|_| "en_US".into());
    let provider = whatsapp_service::WhatsAppService::new(
        state.config.meta_whatsapp_token.clone(),
        state.config.meta_whatsapp_phone_number_id.clone(),
        state.config.meta_graph_api_version.clone(),
    );
    provider.validate_config()?;
    whatsapp_service::require_approved_template(state, &name, &language, "UTILITY").await?;
    let Some((id, attempt, _)) = claim(state, "whatsapp").await? else {
        return Ok(());
    };
    let (status, provider_id, last_error) = match eligible_contact(state, id, "whatsapp").await? {
        None => ("CANCELLED", None, Some("recipient_ineligible")),
        Some(recipient) => match provider
            .send_owner_welcome_template(&recipient, &name, &language, id)
            .await
        {
            Ok(id) => ("ACCEPTED", Some(id), None),
            Err("provider_rate_limited") if attempt < 6 => {
                ("PENDING", None, Some("provider_rate_limited"))
            }
            Err("provider_outcome_unknown") => {
                ("UNCERTAIN", None, Some("provider_outcome_unknown"))
            }
            Err(code) => ("FAILED", None, Some(code)),
        },
    };
    finish(
        state,
        "whatsapp",
        id,
        attempt,
        status,
        provider_id,
        last_error,
    )
    .await
}

pub(crate) async fn mark_whatsapp_status(
    state: &AppState,
    provider_id: &str,
    status: &str,
    opaque: Option<&str>,
) -> Result<(), AppError> {
    if !whatsapp_service::valid_message_id(provider_id)
        || !matches!(status, "sent" | "delivered" | "read" | "failed")
    {
        return Ok(());
    }
    let request = opaque
        .and_then(|value| value.strip_prefix("plant-owner-welcome/"))
        .and_then(|id| id.parse::<Uuid>().ok());
    sqlx::query(
        "UPDATE plant_owner_welcome_deliveries
         SET status=$3,provider_id=$1,
             last_error=CASE WHEN $3='FAILED' THEN 'provider_reported_failure' END
         WHERE channel='whatsapp'
           AND (provider_id=$1 OR (request_id=$2 AND provider_id IS NULL))
           AND ((status IN ('SENDING','UNCERTAIN','ACCEPTED') AND $3 IN ('SENT','DELIVERED','READ','FAILED'))
             OR (status='SENT' AND $3 IN ('DELIVERED','READ','FAILED'))
             OR (status='DELIVERED' AND $3='READ'))",
    )
    .bind(provider_id)
    .bind(request)
    .bind(status.to_ascii_uppercase())
    .execute(&state.db)
    .await?;
    Ok(())
}
