//! Supervisors and explicitly authorized adaptive staff may acknowledge an incident, never close it.
//! Plant Owners retain final resolution and can see the RESPONDING state.
use crate::{
    auth::{account_sessions::header_session_jti, middleware::check_role, AuthUser},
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
use uuid::Uuid;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AcknowledgeRequest {
    reason: String,
}

pub async fn acknowledge(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<Uuid>,
    Json(request): Json<AcknowledgeRequest>,
) -> Result<Json<Value>, AppError> {
    check_role(&auth, &["supervisor"])?;
    acknowledge_impl(state, auth, id, request, None).await
}

/// Separate action contract: an adaptive allocation alone is never sufficient.
pub async fn acknowledge_adaptive(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    Json(request): Json<AcknowledgeRequest>,
) -> Result<Json<Value>, AppError> {
    let session = header_session_jti(&headers, &state.config.jwt_secret, auth.user_id)?;
    acknowledge_impl(state, auth, id, request, Some(session)).await
}

async fn acknowledge_impl(
    state: AppState,
    auth: AuthUser,
    id: Uuid,
    request: AcknowledgeRequest,
    adaptive_session: Option<Uuid>,
) -> Result<Json<Value>, AppError> {
    let reason = request.reason.trim();
    if !(10..=500).contains(&reason.chars().count()) {
        return Err(AppError::BadRequest(
            "A response note of 10–500 characters is required".into(),
        ));
    }

    let mut tx = state.db.begin().await?;
    let row: Option<(String, Option<Uuid>, Option<Uuid>)> = sqlx::query_as(
        "SELECT status,plant_id,load_id FROM driver_sos_alerts WHERE id=$1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let (status, explicit_plant, load) =
        row.ok_or_else(|| AppError::NotFound("Incident not found".into()))?;
    let plant = if let Some(plant) = explicit_plant {
        plant
    } else {
        let load =
            load.ok_or_else(|| AppError::NotFound("Incident not found in one plant".into()))?;
        sqlx::query_scalar(
            "SELECT o.plant_id FROM order_loads l JOIN orders o ON o.id=l.order_id
             WHERE l.id=$1 FOR SHARE OF l,o",
        )
        .bind(load)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| AppError::NotFound("Incident not found in one plant".into()))?
    };
    let (workspace_version, operational_role) = if let Some(session) = adaptive_session {
        let (version, role) = super::staff_adaptive_workspace::require_edit_action(
            &mut tx,
            &auth,
            plant,
            session,
            super::staff_adaptive_workspace::AdaptiveAction::AcknowledgeIncident,
        )
        .await?;
        (Some(version), role)
    } else {
        // Keep membership stable until the mutation and audit commit.
        let assigned: Option<Uuid> = sqlx::query_scalar(
            "SELECT ps.user_id FROM plant_staff ps JOIN users u ON u.id=ps.user_id
             JOIN rmc_plants p ON p.id=ps.plant_id
             WHERE ps.plant_id=$1 AND ps.user_id=$2 AND ps.role=$3 AND u.role=ps.role
             AND ps.is_active AND ps.removed_at IS NULL AND ps.employment_status='ACTIVE'
             AND u.is_active AND p.is_active FOR SHARE OF ps,u,p",
        )
        .bind(plant)
        .bind(auth.user_id)
        .bind(&auth.role)
        .fetch_optional(&mut *tx)
        .await?;
        if assigned.is_none() {
            return Err(AppError::Forbidden(
                "Active plant staff assignment required".into(),
            ));
        }
        super::staff_module_permissions::require_staff_permission(
            &mut tx,
            &auth,
            plant,
            "incidents",
            super::staff_module_permissions::Action::Edit,
        )
        .await?;
        (None, None)
    };
    match status.as_str() {
        "RESPONDING" => {
            tx.commit().await?;
            return Ok(Json(
                json!({"success":true,"status":"RESPONDING","already_acknowledged":true}),
            ));
        }
        "OPEN" => {}
        _ => {
            return Err(AppError::Conflict(
                "Only open incidents can be acknowledged".into(),
            ))
        }
    }

    sqlx::query("UPDATE driver_sos_alerts SET status='RESPONDING' WHERE id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
         VALUES($1,$2,'driver_sos_alert',$3,$4)",
    )
    .bind(auth.user_id)
    .bind(if adaptive_session.is_some() {
        "adaptive.incident.acknowledge"
    } else {
        "supervisor.incident.acknowledge"
    })
    .bind(id.to_string())
    .bind(
        json!({"plant_id":plant,"reason":reason,"status":"RESPONDING",
        "canonical_role":auth.role,"workspace_version":workspace_version,
        "operational_role":operational_role,"result":"success"}),
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO notifications(user_id,title,body,notification_type,reference_id)
         SELECT p.owner_id,'Incident response in progress',
           'An authorized staff member acknowledged a safety incident. Review and resolve it in the incident register.',
           'incident_responding',$2
         FROM rmc_plants p WHERE p.id=$1 AND p.owner_id IS NOT NULL",
    )
    .bind(plant)
    .bind(id.to_string())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"success":true,"status":"RESPONDING"})))
}
