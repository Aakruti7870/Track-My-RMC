use crate::{auth::control_center::WebAdmin, error::AppError, state::AppState};
use axum::{
    extract::{Path, State},
    http::HeaderMap,
    response::IntoResponse,
    Json,
};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum DirectPlan {
    Grant {
        owner_id: Uuid,
        sku: String,
        catalog_version: i64,
        reason: String,
    },
    Collect {
        subscription_id: Uuid,
        receipt: String,
    },
}

pub(super) async fn update(
    State(state): State<AppState>,
    admin: WebAdmin,
    headers: HeaderMap,
    Path(plant): Path<Uuid>,
    Json(input): Json<DirectPlan>,
) -> Result<impl IntoResponse, AppError> {
    for permission in [
        "plant.view",
        "user.view",
        "payment.view",
        "plant_owners.manage",
    ] {
        admin.require(permission)?;
    }
    let mut tx = state.db.begin().await?;
    super::control_center_routes::require_recent_step_up_using(&mut *tx, &admin, &headers).await?;
    let id = match input {
        DirectPlan::Grant {
            owner_id,
            sku,
            catalog_version,
            reason,
        } => {
            let reason = reason.trim();
            if !(10..=500).contains(&reason.chars().count()) || reason.chars().any(char::is_control)
            {
                return Err(AppError::BadRequest(
                    "Enter a reason of 10–500 printable characters".into(),
                ));
            }
            sqlx::query_scalar::<_, Option<Uuid>>("SELECT grant_direct_plan($1,$2,$3,$4,$5,$6)")
                .bind(plant)
                .bind(owner_id)
                .bind(admin.user_id)
                .bind(sku)
                .bind(catalog_version)
                .bind(reason)
                .fetch_one(&mut *tx)
                .await?
                .ok_or_else(|| AppError::Conflict("Refresh the plant and pricing. Check approval, owner, existing plans and unresolved payments.".into()))?
        }
        DirectPlan::Collect {
            subscription_id,
            receipt,
        } => {
            let receipt = receipt.trim();
            if !(6..=100).contains(&receipt.chars().count())
                || receipt.chars().any(char::is_control)
            {
                return Err(AppError::BadRequest(
                    "Enter a valid receipt reference".into(),
                ));
            }
            let result = sqlx::query(
                "UPDATE admin_direct_plans SET collected_at=clock_timestamp(),collected_by=$3,receipt_ref=$4
                 WHERE plant_id=$1 AND subscription_id=$2 AND collected_at IS NULL",
            )
            .bind(plant)
            .bind(subscription_id)
            .bind(admin.user_id)
            .bind(receipt)
            .execute(&mut *tx)
            .await;
            match result {
                Ok(done) if done.rows_affected() == 1 => {}
                Err(e)
                    if !e
                        .as_database_error()
                        .is_some_and(|db| db.is_unique_violation()) =>
                {
                    return Err(e.into())
                }
                _ => {
                    return Err(AppError::Conflict(
                        "Balance unavailable or receipt already used".into(),
                    ))
                }
            }
            sqlx::query(
                "INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
                 VALUES($1,'direct_plan.collected','plant',$2,$3)",
            )
            .bind(admin.user_id)
            .bind(plant.to_string())
            .bind(json!({"subscription_id":subscription_id}))
            .execute(&mut *tx)
            .await?;
            subscription_id
        }
    };
    tx.commit().await?;
    Ok((crate::auth::NO_STORE, Json(json!({"subscription_id":id}))))
}
