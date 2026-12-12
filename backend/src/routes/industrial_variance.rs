//! Owner-attested pilot material variance and comparison evidence. Read-only ERP.
use crate::{
    auth::{middleware::check_role, AuthUser},
    error::AppError,
    state::AppState,
};
use axum::{
    extract::{Path, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

type Reply = Result<Json<Value>, AppError>;

pub async fn report(
    State(state): State<AppState>,
    owner: AuthUser,
    Path(plant): Path<Uuid>,
) -> Reply {
    check_role(&owner, &["owner", "plant_owner"])?;
    let value: Value = sqlx::query_scalar(include_str!("industrial_variance/report.sql"))
        .bind(plant)
        .bind(owner.user_id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::Forbidden("Active plant ownership required".into()))?;
    Ok(Json(value))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Review {
    outcome: String,
    evidence_reference: String,
    reason: String,
}

fn printable(s: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&s.trim().chars().count()) && !s.chars().any(char::is_control)
}

pub async fn review(
    State(state): State<AppState>,
    owner: AuthUser,
    Path((plant, device, event)): Path<(Uuid, Uuid, Uuid)>,
    Json(body): Json<Review>,
) -> Reply {
    check_role(&owner, &["owner", "plant_owner"])?;
    if !matches!(body.outcome.as_str(), "ACCEPTED_FOR_ANALYSIS" | "REJECTED")
        || !printable(&body.evidence_reference, 5, 150)
        || !printable(&body.reason, 10, 500)
    {
        return Err(AppError::BadRequest(
            "Outcome, evidence reference and reason required".into(),
        ));
    }
    let mut tx = state.db.begin().await?;
    sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM rmc_plants WHERE id=$1 AND owner_id=$2 AND is_active FOR SHARE",
    )
    .bind(plant)
    .bind(owner.user_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::Forbidden("Active plant ownership required".into()))?;
    let inserted = sqlx::query(
        "INSERT INTO industrial_observation_reviews(device_id,event_id,reviewer_id,outcome,evidence_reference,reason)
         SELECT o.device_id,o.event_id,$4,$5,$6,$7 FROM industrial_observations o
         JOIN production_batches b ON b.id=o.batch_id AND b.plant_id=o.plant_id
         WHERE o.plant_id=$1 AND o.device_id=$2 AND o.event_id=$3 AND o.source_mode='PILOT'
           AND o.kind='batch' AND o.batch_id IS NOT NULL
           AND NOT EXISTS (SELECT 1 FROM play_review_fixtures f
                           WHERE f.plant_id=b.plant_id OR f.user_id=b.batcher_id)
         ON CONFLICT DO NOTHING",
    )
    .bind(plant)
    .bind(device)
    .bind(event)
    .bind(owner.user_id)
    .bind(&body.outcome)
    .bind(body.evidence_reference.trim())
    .bind(body.reason.trim())
    .execute(&mut *tx)
    .await?;
    if inserted.rows_affected() != 1 {
        return Err(AppError::Conflict(
            "Observation unavailable or already reviewed".into(),
        ));
    }
    sqlx::query(
        "INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
         VALUES($1,'industrial.observation.review','industrial_observation',$2,$3)",
    )
    .bind(owner.user_id)
    .bind(event.to_string())
    .bind(json!({"plant_id":plant,"device_id":device,"outcome":body.outcome}))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"reviewed":true})))
}
