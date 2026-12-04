//! First activation stage: explicit cross-role read-only collection access.
//! Never converts a staff account into an owner/admin or bypasses check_role.
use super::{staff_lifecycle, staff_workspace_drafts as drafts};
use crate::{
    auth::{control_center::WebAdmin, AuthUser},
    error::AppError,
    state::AppState,
};
use axum::{
    extract::{Path, State},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{PgPool, Postgres, Transaction};
use std::collections::HashSet;
use uuid::Uuid;

pub const SUPPORTED: [&str; 6] = [
    "dispatch_queue",
    "production_queue",
    "quality_register",
    "fleet_availability",
    "material_inventory",
    "billing_ledger",
];

pub(crate) fn collection_module(kind: &str) -> Option<&'static str> {
    match kind {
        "dispatch" => Some("dispatch_queue"),
        "production" => Some("production_queue"),
        "quality" => Some("quality_register"),
        "fleet" => Some("fleet_availability"),
        "inventory" => Some("material_inventory"),
        "invoices" | "ledger" => Some("billing_ledger"),
        _ => None,
    }
}

// Keep the membership predicate shared by metadata and every data query.
// Role equality remains the canonical employment role, not a synthetic role.
// Do not accept a client plant ID or a caller-supplied SQL fragment.
pub(crate) const ACTIVE_SCOPE: &str = r#"
    FROM plant_staff_adaptive_workspaces w
    JOIN plant_staff ps ON ps.plant_id=w.plant_id AND ps.user_id=w.user_id
        AND ps.assignment_id=w.assignment_id
    JOIN users u ON u.id=ps.user_id
    JOIN rmc_plants p ON p.id=w.plant_id AND p.owner_id=w.owner_id
    JOIN users owner ON owner.id=p.owner_id
    WHERE w.user_id=$1 AND u.role=$2 AND ps.role=u.role
      AND u.is_active AND u.work_email_verified_at IS NOT NULL
      AND ps.is_active AND ps.removed_at IS NULL AND ps.employment_status='ACTIVE'
      AND p.is_active AND owner.is_active AND owner.role IN ('owner','plant_owner')
      AND EXISTS(SELECT 1 FROM plant_listing_requests r
          WHERE r.plant_id=p.id AND r.status='APPROVED')
      AND EXISTS(SELECT 1 FROM user_totp_credentials t
          WHERE t.user_id=u.id AND t.is_enabled)
"#;

#[derive(Serialize, sqlx::FromRow)]
pub struct EffectiveWorkspace {
    plant_id: Uuid,
    label: String,
    version: i64,
    modules: Vec<String>,
}

pub async fn effective(
    db: &PgPool,
    user: &AuthUser,
) -> Result<Option<EffectiveWorkspace>, AppError> {
    if !staff_lifecycle::ROLES.contains(&user.role.as_str()) {
        return Ok(None);
    }
    let query =
        format!("SELECT w.plant_id,w.label,w.draft_version AS version,w.modules {ACTIVE_SCOPE}");
    Ok(sqlx::query_as(&query)
        .bind(user.user_id)
        .bind(&user.role)
        .fetch_optional(db)
        .await?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Activate {
    version: i64,
    reason: String,
    owner_authorized: bool,
    enabled: bool,
}

fn validate_allocation(assignments: &[drafts::Assignment]) -> Result<(), AppError> {
    if assignments.is_empty() || assignments.len() > SUPPORTED.len() {
        return Err(AppError::Conflict(
            "Allocate one or more supported read-only modules".into(),
        ));
    }
    let mut users = HashSet::new();
    let mut modules = HashSet::new();
    for a in assignments {
        let id = a
            .staff_user_id
            .ok_or_else(|| AppError::Conflict("Register and link all employees first".into()))?;
        if !users.insert(id) || !a.planned_email.is_empty() || a.modules.is_empty() {
            return Err(AppError::Conflict(
                "Link one unique employee and at least one module to every workspace".into(),
            ));
        }
        for key in &a.modules {
            if !SUPPORTED.contains(&key.as_str()) || !modules.insert(key) {
                return Err(AppError::Conflict(
                    "Activation accepts unique supported read-only modules only".into(),
                ));
            }
        }
    }
    Ok(())
}

async fn revoke_sessions(tx: &mut Transaction<'_, Postgres>, user: Uuid) -> Result<(), AppError> {
    sqlx::query("UPDATE users SET active_session_jti=NULL,auth_revoked_at=clock_timestamp(),updated_at=NOW() WHERE id=$1")
        .bind(user).execute(&mut **tx).await?;
    sqlx::query("DELETE FROM account_refresh_tokens WHERE user_id=$1")
        .bind(user)
        .execute(&mut **tx)
        .await?;
    sqlx::query("UPDATE staff_mfa_challenges SET consumed_at=clock_timestamp() WHERE user_id=$1 AND consumed_at IS NULL")
        .bind(user).execute(&mut **tx).await?;
    Ok(())
}

pub async fn set_activation(
    State(state): State<AppState>,
    admin: WebAdmin,
    Path(plant): Path<Uuid>,
    Json(body): Json<Activate>,
) -> Result<Json<Value>, AppError> {
    let reason = body.reason.trim();
    if !(10..=500).contains(&reason.chars().count()) || body.version < 1 {
        return Err(AppError::BadRequest(
            "Provide the saved version and a reason of 10–500 characters".into(),
        ));
    }
    if body.enabled && !body.owner_authorized {
        return Err(AppError::BadRequest(
            "Record the plant owner's authorization before activation".into(),
        ));
    }
    let mut tx = state.db.begin().await?;
    drafts::lock_admin(&mut tx, &admin, true).await?;
    // Deactivation must work even when a plant or its owner is no longer active.
    let owner = if body.enabled {
        Some(drafts::lock_plant(&mut tx, plant).await?)
    } else {
        let found: Option<Uuid> =
            sqlx::query_scalar("SELECT id FROM rmc_plants WHERE id=$1 FOR UPDATE")
                .bind(plant)
                .fetch_optional(&mut *tx)
                .await?;
        if found.is_none() {
            return Err(AppError::NotFound("Plant not found".into()));
        }
        None
    };
    let (mode, assignments) = drafts::locked_draft(&mut tx, plant, body.version).await?;
    let mut affected: Vec<Uuid> = sqlx::query_scalar(
        "SELECT user_id FROM plant_staff_adaptive_workspaces WHERE plant_id=$1 ORDER BY user_id",
    )
    .bind(plant)
    .fetch_all(&mut *tx)
    .await?;
    let mut ready = Vec::new();
    if let Some(owner) = owner {
        if mode != "MULTI_ROLE" {
            return Err(AppError::Conflict(
                "Save a multi-role configuration before activation".into(),
            ));
        }
        validate_allocation(&assignments)?;
        for a in assignments {
            let user = a
                .staff_user_id
                .ok_or_else(|| AppError::Conflict("Employee not linked".into()))?;
            let assignment: Option<Uuid> = sqlx::query_scalar(
                "SELECT ps.assignment_id FROM plant_staff ps JOIN users u ON u.id=ps.user_id
                WHERE ps.plant_id=$1 AND ps.user_id=$2 AND u.is_active AND u.role=ps.role
                AND ps.role IN ('dispatcher','operator','supervisor','accountant','quality_engineer','fleet_manager','store_manager')
                AND ps.is_active AND ps.removed_at IS NULL
                AND ps.employment_status='ACTIVE' AND u.work_email_verified_at IS NOT NULL
                AND EXISTS(SELECT 1 FROM user_totp_credentials t WHERE t.user_id=u.id AND t.is_enabled)
                AND NOT EXISTS(SELECT 1 FROM plant_staff other WHERE other.user_id=u.id
                    AND other.plant_id<>ps.plant_id AND other.removed_at IS NULL)
                FOR UPDATE OF u,ps",
            ).bind(plant).bind(user)
                .fetch_optional(&mut *tx).await?;
            let assignment = assignment.ok_or_else(|| AppError::Conflict(
                "Every linked employee must have one active assignment, verified work email and MFA".into()
            ))?;
            ready.push((user, assignment, owner, a.label, a.modules));
            affected.push(user);
        }
    }
    sqlx::query("DELETE FROM plant_staff_adaptive_workspaces WHERE plant_id=$1")
        .bind(plant)
        .execute(&mut *tx)
        .await?;
    for (user, assignment, owner, label, modules) in &ready {
        sqlx::query(
            "INSERT INTO plant_staff_adaptive_workspaces
            (plant_id,user_id,assignment_id,owner_id,draft_version,label,modules,activated_by)
            VALUES($1,$2,$3,$4,$5,$6,$7,$8)",
        )
        .bind(plant)
        .bind(user)
        .bind(assignment)
        .bind(owner)
        .bind(body.version)
        .bind(label)
        .bind(modules)
        .bind(admin.user_id)
        .execute(&mut *tx)
        .await?;
    }
    affected.sort_unstable();
    affected.dedup();
    for user in &affected {
        revoke_sessions(&mut tx, *user).await?;
    }
    // Bump draft version so two concurrent activation requests cannot both apply.
    let next = body
        .version
        .checked_add(1)
        .ok_or_else(|| AppError::Conflict("Version limit reached".into()))?;
    sqlx::query(
        "UPDATE plant_staff_workspace_drafts SET version=$2,updated_by=$3,
        updated_at=clock_timestamp() WHERE plant_id=$1",
    )
    .bind(plant)
    .bind(next)
    .bind(admin.user_id)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
        VALUES($1,'control_center.staff_workspace_activation','rmc_plant',$2,$3)",
    )
    .bind(admin.user_id)
    .bind(plant.to_string())
    .bind(json!({
        "version":next,"activated_draft_version":body.version,"enabled":body.enabled,
        "owner_authorized":body.owner_authorized,"reason":reason,
        "access":"READ_ONLY","affected_users":affected
    }))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(
        json!({"success":true,"effective_mode":if body.enabled {"MULTI_ROLE_READ_ONLY"} else {"STANDARD"},"version":next}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn assignment(modules: &[&str]) -> drafts::Assignment {
        drafts::Assignment {
            staff_user_id: Some(Uuid::new_v4()),
            label: "Fixture".into(),
            planned_email: String::new(),
            modules: modules.iter().map(|s| s.to_string()).collect(),
        }
    }
    #[test]
    fn only_explicit_read_only_collections_are_supported() {
        assert_eq!(collection_module("ledger"), Some("billing_ledger"));
        assert_eq!(collection_module("quality"), Some("quality_register"));
        for kind in [
            "kyc",
            "users",
            "drivers",
            "incidents",
            "plants",
            "payroll",
            "approve",
        ] {
            assert!(collection_module(kind).is_none());
        }
        assert!(validate_allocation(&[assignment(&SUPPORTED)]).is_ok());
        assert!(validate_allocation(&[assignment(&["payroll"])]).is_err());
        assert!(validate_allocation(&[
            assignment(&["dispatch_queue"]),
            assignment(&["dispatch_queue"])
        ])
        .is_err());
        let mut pending = assignment(&["dispatch_queue"]);
        pending.staff_user_id = None;
        assert!(validate_allocation(&[pending]).is_err());
    }
}
