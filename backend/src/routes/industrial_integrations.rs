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
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

type Reply = Result<Json<Value>, AppError>;

async fn overview(state: &AppState, plant: Uuid, owner: Option<Uuid>) -> Reply {
    let rows: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('category', c.category, 'name', c.display_name,
            'status', r.status, 'revision', r.revision, 'updated_at', r.updated_at,
            'requestable', c.requestable)
         FROM rmc_plants p CROSS JOIN integration_categories c
         LEFT JOIN plant_integration_requests r ON r.plant_id=p.id AND r.category=c.category
            AND ($2::uuid IS NULL OR r.owner_id=p.owner_id)
         WHERE p.id=$1 AND p.is_active AND ($2::uuid IS NULL OR p.owner_id=$2)
         ORDER BY c.position,c.category",
    )
    .bind(plant)
    .bind(owner)
    .fetch_all(&state.db)
    .await?;
    if rows.is_empty() {
        return Err(AppError::NotFound("Active plant unavailable".into()));
    }
    Ok(Json(json!({"plant_id":plant,"categories":rows})))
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

async fn audit(
    tx: &mut Transaction<'_, Postgres>,
    actor: Uuid,
    plant: Uuid,
    category: &str,
    action: &str,
    revision: i32,
    reason: &str,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
         VALUES($1,$2,'industrial_integration',$3,$4)",
    )
    .bind(actor)
    .bind(action)
    .bind(plant.to_string())
    .bind(json!({"category":category,"revision":revision,"reason":reason}))
    .execute(&mut **tx)
    .await?;
    Ok(())
}

pub async fn request_setup(
    State(state): State<AppState>,
    owner: AuthUser,
    Path((plant, category)): Path<(Uuid, String)>,
) -> Reply {
    check_role(&owner, &["owner", "plant_owner"])?;
    let mut tx = state.db.begin().await?;
    // Serialize with ownership transfer and admin review before touching request rows.
    sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM rmc_plants WHERE id=$1 AND owner_id=$2 AND is_active FOR SHARE",
    )
    .bind(plant)
    .bind(owner.user_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::Forbidden("Active plant ownership required".into()))?;
    let requested: Option<i32> = sqlx::query_scalar(
        "INSERT INTO plant_integration_requests(plant_id,category,owner_id,status)
         SELECT $1,category,$3,'REQUESTED' FROM integration_categories
         WHERE category=$2 AND requestable
         ON CONFLICT(plant_id,category) DO UPDATE SET owner_id=EXCLUDED.owner_id,
            status='REQUESTED',revision=plant_integration_requests.revision+1,
            updated_at=clock_timestamp()
         WHERE plant_integration_requests.owner_id <> EXCLUDED.owner_id
         RETURNING revision",
    )
    .bind(plant)
    .bind(&category)
    .bind(owner.user_id)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(revision) = requested {
        audit(
            &mut tx,
            owner.user_id,
            plant,
            &category,
            "integration.request",
            revision,
            "Owner requested commissioning",
        )
        .await?;
    }
    let status: String = sqlx::query_scalar(
        "SELECT status FROM plant_integration_requests WHERE plant_id=$1 AND category=$2 AND owner_id=$3",
    )
    .bind(plant)
    .bind(&category)
    .bind(owner.user_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::BadRequest("Setup is unavailable for this category".into()))?;
    tx.commit().await?;
    Ok(Json(json!({"status":status})))
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewAction {
    Approve,
    Suspend,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Review {
    action: ReviewAction,
    reason: String,
    revision: i32,
}

pub async fn review(
    State(state): State<AppState>,
    admin: WebAdmin,
    headers: HeaderMap,
    Path((plant, category)): Path<(Uuid, String)>,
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
    let (status, action) = match body.action {
        ReviewAction::Approve => ("APPROVED", "integration.approve_setup"),
        ReviewAction::Suspend => ("SUSPENDED", "integration.suspend"),
    };
    let mut tx = state.db.begin().await?;
    require_recent_step_up_using(&mut *tx, &admin, &headers).await?;
    let owner: Option<Uuid> =
        sqlx::query_scalar("SELECT owner_id FROM rmc_plants WHERE id=$1 AND is_active FOR SHARE")
            .bind(plant)
            .fetch_optional(&mut *tx)
            .await?
            .flatten();
    let revision: i32 = sqlx::query_scalar(
        "UPDATE plant_integration_requests SET status=$4, revision=revision+1,
             updated_at=clock_timestamp()
         WHERE plant_id=$1 AND category=$2 AND revision=$3 AND owner_id=$5 AND status<>$4
             AND ($4='SUSPENDED' OR status IN ('REQUESTED','SUSPENDED'))
         RETURNING revision",
    )
    .bind(plant)
    .bind(&category)
    .bind(body.revision)
    .bind(status)
    .bind(owner)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::Conflict("Request changed. Refresh before review.".into()))?;
    audit(
        &mut tx,
        admin.user_id,
        plant,
        &category,
        action,
        revision,
        reason,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"status":status,"revision":revision})))
}
