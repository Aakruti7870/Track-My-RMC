//! Production commercial invoice and renewal messages, independently gated.
//! Provider acceptance is not proof of delivery.
use crate::{error::AppError, services::email_service::EmailService, state::AppState};
use sqlx::Row;
use uuid::Uuid;

fn enabled(state: &AppState) -> bool {
    state.config.environment.eq_ignore_ascii_case("production")
        && std::env::var("COMMERCIAL_LIVE_EMAIL_ENABLED")
            .ok()
            .as_deref()
            == Some("true")
}

pub async fn enqueue_reminders(state: &AppState) -> Result<(), AppError> {
    if !state.config.environment.eq_ignore_ascii_case("production")
        || std::env::var("COMMERCIAL_LIVE_REMINDERS_ENABLED")
            .ok()
            .as_deref()
            != Some("true")
    {
        return Ok(());
    }
    enqueue_reminders_db(&state.db).await
}

/// Database-only queue operation; also used by synthetic regression tests.
pub async fn enqueue_reminders_db(db: &sqlx::PgPool) -> Result<(), AppError> {
    // The unique event key makes owner email and all in-app notices atomic
    // and idempotent across replicas. A renewal changes the expiration key.
    sqlx::query(
        "WITH current_terms AS (
            SELECT e.plant_id,MAX(s.current_period_end) AS expiry
            FROM commercial_live_entitlements e JOIN plant_plan_subscriptions s ON s.id=e.subscription_id
            WHERE NOT e.refund_review AND s.status='ACTIVE' GROUP BY e.plant_id
        ), due AS (
            SELECT p.id AS plant_id,p.name,p.owner_id,u.email,u.work_email_verified_at,t.expiry,
                CASE WHEN t.expiry<=NOW() THEN 0 WHEN t.expiry<=NOW()+INTERVAL '1 day' THEN 1
                    WHEN t.expiry<=NOW()+INTERVAL '3 days' THEN 3 ELSE 7 END AS threshold
            FROM current_terms t JOIN rmc_plants p ON p.id=t.plant_id JOIN users u ON u.id=p.owner_id
            WHERE p.is_active AND u.is_active AND t.expiry<=NOW()+INTERVAL '7 days'
              AND t.expiry>NOW()-INTERVAL '1 day'
              AND NOT EXISTS(SELECT 1 FROM play_review_fixtures f WHERE f.plant_id=p.id OR f.user_id=u.id)
        ), queued AS (
            INSERT INTO commercial_live_outbox(event_key,plant_id,recipient_user,recipient,subject,body,reminder_end,state)
            SELECT 'renewal/'||plant_id::text||'/'||EXTRACT(EPOCH FROM expiry)::text||'/'||threshold||'/'||owner_id::text,
                plant_id,owner_id,COALESCE(email,''),
                CASE WHEN threshold=0 THEN 'TrackMyRMC subscription expired' ELSE 'TrackMyRMC renewal reminder' END,
                name||' subscription '||CASE WHEN threshold=0 THEN 'expired on ' ELSE 'expires on ' END||
                (expiry AT TIME ZONE 'Asia/Kolkata')::date::text||'. Existing plant records are retained. '||
                'Support: +91 74982 86760 / support@trackmyrmc.com',expiry,
                CASE WHEN email IS NULL OR work_email_verified_at IS NULL THEN 'CANCELLED' ELSE 'PENDING' END
            FROM due ON CONFLICT(event_key) DO NOTHING RETURNING plant_id,recipient_user,subject,body,id
        ), recipients AS (
            SELECT q.id,q.subject,q.body,q.recipient_user AS user_id FROM queued q
            UNION
            SELECT q.id,q.subject,q.body,ps.user_id FROM queued q JOIN plant_staff ps ON ps.plant_id=q.plant_id
                JOIN users u ON u.id=ps.user_id AND u.role=ps.role AND u.is_active
                WHERE ps.is_active AND ps.removed_at IS NULL AND ps.employment_status='ACTIVE'
                AND ps.role IN ('admin','dispatcher','supervisor','operator','quality_engineer','accountant','store_manager','fleet_manager')
        )
        INSERT INTO notifications(user_id,title,body,notification_type,reference_id)
        SELECT user_id,subject,body,'commercial_renewal',id::text FROM recipients",
    )
    .execute(db)
    .await?;
    Ok(())
}

pub async fn tick_email(state: &AppState) -> Result<(), AppError> {
    if !enabled(state) {
        return Ok(());
    }
    let email = EmailService::new(
        state.config.email_api_key.clone(),
        state.config.email_from_address.clone(),
    );
    if email.validate_config().is_err() {
        return Ok(());
    }
    // Suppress stale reminders after renewal, refund review or owner change.
    sqlx::query(
        "UPDATE commercial_live_outbox q SET state=CASE WHEN attempts>0 THEN 'UNCERTAIN' ELSE 'CANCELLED' END
         WHERE (q.state='PENDING' OR (q.state='SENDING' AND q.available_at<=NOW())) AND q.reminder_end IS NOT NULL AND NOT EXISTS(
            SELECT 1 FROM rmc_plants p JOIN users u ON u.id=p.owner_id
            WHERE p.id=q.plant_id AND p.is_active AND u.is_active AND u.id=q.recipient_user
            AND u.email=q.recipient AND u.work_email_verified_at IS NOT NULL
            AND q.reminder_end=(SELECT MAX(s.current_period_end) FROM commercial_live_entitlements e
                JOIN plant_plan_subscriptions s ON s.id=e.subscription_id WHERE e.plant_id=p.id
                AND NOT e.refund_review AND s.status='ACTIVE'))",
    )
    .execute(&state.db)
    .await?;
    sqlx::query(
        "UPDATE commercial_live_outbox SET state='UNCERTAIN' WHERE state IN ('PENDING','SENDING')
         AND available_at<=NOW() AND (attempts>=6 OR first_attempt_at<=NOW()-INTERVAL '23 hours')",
    )
    .execute(&state.db)
    .await?;
    let row = sqlx::query(
        "WITH due AS (SELECT id FROM commercial_live_outbox WHERE state IN ('PENDING','SENDING')
         AND available_at<=NOW() AND attempts<6
         AND (first_attempt_at IS NULL OR first_attempt_at>NOW()-INTERVAL '23 hours')
         ORDER BY available_at,id LIMIT 1 FOR UPDATE SKIP LOCKED)
         UPDATE commercial_live_outbox q SET state='SENDING',attempts=attempts+1,
         first_attempt_at=COALESCE(first_attempt_at,NOW()),available_at=NOW()+INTERVAL '2 minutes'
         FROM due WHERE q.id=due.id RETURNING q.id,q.recipient,q.subject,q.body,q.attempts",
    )
    .fetch_optional(&state.db)
    .await?;
    let Some(row) = row else {
        return Ok(());
    };
    let id: Uuid = row.get("id");
    let attempt: i32 = row.get("attempts");
    let recipient: String = row.get("recipient");
    let subject: String = row.get("subject");
    let body: String = row.get("body");
    let (status, provider) = match email
        .send_commercial_live_message(&recipient, id, &subject, &body)
        .await
    {
        Ok(id) => ("ACCEPTED", Some(id)),
        Err("provider_rejected") => ("FAILED", None),
        Err(_) if attempt >= 6 => ("UNCERTAIN", None),
        Err(_) => ("PENDING", None),
    };
    sqlx::query(
        "UPDATE commercial_live_outbox SET state=$3,provider_id=$4,available_at=NOW()+INTERVAL '2 minutes'
         WHERE id=$1 AND attempts=$2 AND state='SENDING'",
    )
    .bind(id)
    .bind(attempt)
    .bind(status)
    .bind(provider)
    .execute(&state.db)
    .await?;
    Ok(())
}
