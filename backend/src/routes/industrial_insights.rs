//! Read-only industrial planning and management evidence. No control writes.
use crate::{
    auth::{control_center::WebAdmin, middleware::check_role, AuthUser},
    error::AppError,
    state::AppState,
};
use axum::{
    extract::{Path, State},
    http::HeaderMap,
    response::IntoResponse,
    Json,
};
use serde_json::Value;
use uuid::Uuid;

pub async fn owner_snapshot(
    State(state): State<AppState>,
    user: AuthUser,
    Path(plant): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    check_role(&user, &["owner", "plant_owner"])?;
    // Scope the actual read to the current owner in the same SQL statement.
    let data: Value = sqlx::query_scalar(include_str!("industrial_insights/owner.sql"))
        .bind(plant)
        .bind(user.user_id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::Forbidden("Active plant ownership required".into()))?;
    Ok((crate::auth::NO_STORE, Json(data)))
}

pub async fn funding_snapshot(
    State(state): State<AppState>,
    admin: WebAdmin,
    headers: HeaderMap,
) -> Result<impl IntoResponse, AppError> {
    admin.require("system.view")?;
    admin.require("plant.view")?;
    admin.require("payment.view")?;
    super::control_center_routes::require_recent_step_up(&state, &admin, &headers).await?;
    let data: Value = sqlx::query_scalar(include_str!("industrial_insights/funding.sql"))
        .fetch_one(&state.db)
        .await?;
    Ok((crate::auth::NO_STORE, Json(data)))
}
