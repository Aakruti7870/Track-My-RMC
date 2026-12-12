//! Plant-scoped operational review. No endpoint can set a provider outcome,
//! issue a charge/refund, or force entitlement activation.
use crate::{auth::control_center::WebAdmin, error::AppError, state::AppState};
use axum::{
    extract::{Path, State},
    http::HeaderMap,
    response::IntoResponse,
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

async fn authorize(
    state: &AppState,
    admin: &WebAdmin,
    headers: &HeaderMap,
    mutate: bool,
) -> Result<(), AppError> {
    admin.require("plant.view")?;
    admin.require("payment.view")?;
    if mutate {
        admin.require("plant_owners.manage")?;
    }
    crate::routes::control_center_routes::require_recent_step_up(state, admin, headers).await
}

fn checked_reason(reason: &str) -> Result<&str, AppError> {
    let reason = reason.trim();
    if !(10..=500).contains(&reason.chars().count()) || reason.chars().any(char::is_control) {
        return Err(AppError::BadRequest(
            "Enter a reason of 10–500 printable characters".into(),
        ));
    }
    Ok(reason)
}

pub async fn list(
    State(state): State<AppState>,
    admin: WebAdmin,
    headers: HeaderMap,
    Path(plant): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    authorize(&state, &admin, &headers, false).await?;
    let events: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('digest',i.event_digest,'event_type',i.event_type,
            'order_id',o.id,'attempts',i.attempts,'received_at',i.received_at,
            'next_attempt_at',i.next_attempt_at,'completed_at',i.completed_at,
            'can_retry',i.completed_at IS NULL AND i.attempts=20
              AND i.next_attempt_at<=clock_timestamp())
         FROM commercial_razorpay_webhook_inbox i JOIN commercial_live_orders o
           ON o.gateway_order_id ~ '^rz[lr]_[0-9a-f]{32}$'
           AND (i.provider_order_id=o.session_id OR
              (i.provider_order_id IS NULL AND i.provider_payment_id=o.provider_payment_id))
         WHERE o.plant_id=$1 ORDER BY i.received_at DESC LIMIT 100",
    )
    .bind(plant)
    .fetch_all(&state.db)
    .await?;
    let disputes: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',x.provider_id,'order_id',o.id,
            'amount_minor',x.amount_minor,'status',x.provider_status,
            'respond_by',x.respond_by,'requires_review',x.requires_review,
            'last_checked_at',x.last_checked_at,
            'latest_review',(SELECT jsonb_build_object('outcome',r.outcome,
                'reviewed_status',r.reviewed_status,'reviewed_at',r.reviewed_at)
              FROM commercial_provider_exception_reviews r
              WHERE r.gateway_order_id=x.gateway_order_id AND r.kind=x.kind
                AND r.provider_id=x.provider_id ORDER BY r.reviewed_at DESC LIMIT 1))
         FROM commercial_provider_exceptions x JOIN commercial_live_orders o
           ON o.gateway_order_id=x.gateway_order_id
         WHERE o.plant_id=$1 AND x.kind='DISPUTE'
         ORDER BY x.last_checked_at DESC LIMIT 100",
    )
    .bind(plant)
    .fetch_all(&state.db)
    .await?;
    Ok((
        crate::auth::NO_STORE,
        Json(json!({"events":events,"disputes":disputes})),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Replay {
    reason: String,
}

pub async fn replay(
    State(state): State<AppState>,
    admin: WebAdmin,
    headers: HeaderMap,
    Path((plant, digest)): Path<(Uuid, String)>,
    Json(input): Json<Replay>,
) -> Result<impl IntoResponse, AppError> {
    authorize(&state, &admin, &headers, true).await?;
    let reason = checked_reason(&input.reason)?;
    if digest.len() != 64
        || !digest
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return Err(AppError::BadRequest("Invalid event digest".into()));
    }
    let mut tx = state.db.begin().await?;
    // Only exhausted, unleased events can be retried. Limit repeated manual
    // replays and retain the previous attempts in the immutable audit log.
    let changed = sqlx::query(
        "UPDATE commercial_razorpay_webhook_inbox i SET attempts=0,
            lease_token=NULL,next_attempt_at=clock_timestamp()
         WHERE i.event_digest=$1 AND i.completed_at IS NULL AND i.attempts=20
           AND i.next_attempt_at<=clock_timestamp()
           AND EXISTS(SELECT 1 FROM commercial_live_orders o WHERE o.plant_id=$2
              AND o.gateway_order_id ~ '^rz[lr]_[0-9a-f]{32}$'
              AND (i.provider_order_id=o.session_id OR
                (i.provider_order_id IS NULL AND i.provider_payment_id=o.provider_payment_id)))
           AND NOT EXISTS(SELECT 1 FROM audit_logs a WHERE a.action='commercial.webhook.replay'
             AND a.resource_id=$1 AND a.created_at>clock_timestamp()-INTERVAL '1 hour')",
    )
    .bind(&digest)
    .bind(plant)
    .execute(&mut *tx)
    .await?;
    if changed.rows_affected() != 1 {
        return Err(AppError::Conflict("Event not eligible for replay".into()));
    }
    sqlx::query(
        "INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
         VALUES($1,'commercial.webhook.replay','commercial_webhook',$2,
             jsonb_build_object('plant_id',$3::uuid,'reason',$4::text,'previous_attempts',20))",
    )
    .bind(admin.user_id)
    .bind(&digest)
    .bind(plant)
    .bind(reason)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok((crate::auth::NO_STORE, Json(json!({"queued":true}))))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DisputeReview {
    expected_status: String,
    outcome: String,
    reason: String,
}

pub async fn review_dispute(
    State(state): State<AppState>,
    admin: WebAdmin,
    headers: HeaderMap,
    Path((plant, order, dispute)): Path<(Uuid, Uuid, String)>,
    Json(input): Json<DisputeReview>,
) -> Result<impl IntoResponse, AppError> {
    authorize(&state, &admin, &headers, true).await?;
    let reason = checked_reason(&input.reason)?;
    if !matches!(
        input.outcome.as_str(),
        "PROVIDER_ACTION_REQUIRED" | "FINANCE_ACTION_REQUIRED" | "RESOLVED_EXTERNALLY"
    ) {
        return Err(AppError::BadRequest("Invalid review outcome".into()));
    }
    let mut tx = state.db.begin().await?;
    let record: Option<(String, String, bool)> = sqlx::query_as(
        "SELECT x.gateway_order_id,x.provider_status,x.requires_review
         FROM commercial_provider_exceptions x JOIN commercial_live_orders o
           ON o.gateway_order_id=x.gateway_order_id
         WHERE o.plant_id=$1 AND o.id=$2 AND x.kind='DISPUTE' AND x.provider_id=$3
         FOR UPDATE OF x",
    )
    .bind(plant)
    .bind(order)
    .bind(&dispute)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((gateway, status, requires_review)) = record else {
        return Err(AppError::NotFound("Dispute not found".into()));
    };
    if status != input.expected_status
        || (requires_review && input.outcome == "RESOLVED_EXTERNALLY")
    {
        return Err(AppError::Conflict(
            "Reconcile current provider dispute status before resolution".into(),
        ));
    }
    sqlx::query(
        "INSERT INTO commercial_provider_exception_reviews
          (gateway_order_id,kind,provider_id,reviewed_status,outcome,reason,reviewed_by)
         VALUES($1,'DISPUTE',$2,$3,$4,$5,$6)",
    )
    .bind(&gateway)
    .bind(&dispute)
    .bind(&status)
    .bind(&input.outcome)
    .bind(reason)
    .bind(admin.user_id)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
         VALUES($1,'commercial.dispute.review','commercial_order',$2,$3)",
    )
    .bind(admin.user_id)
    .bind(order.to_string())
    .bind(json!({"dispute_id":dispute,"provider_status":status,"outcome":input.outcome,"reason":reason}))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok((crate::auth::NO_STORE, Json(json!({"recorded":true}))))
}
