//! Central Admin planning only. No login, role, permission or session is changed.
use super::staff_module_permissions::{ALL_KEYS, ALL_LABELS};
use crate::{auth::control_center::WebAdmin, error::AppError, state::AppState};
use axum::{
    extract::{Path, State},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;
use uuid::Uuid;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Assignment {
    staff_user_id: Option<Uuid>,
    label: String,
    planned_email: String,
    modules: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveDraft {
    version: i64,
    requested_mode: String,
    assignments: Vec<Assignment>,
    reason: String,
}

fn validate(input: &mut SaveDraft) -> Result<(), AppError> {
    let invalid = |message: &str| AppError::BadRequest(message.into());
    input.reason = input.reason.trim().to_owned();
    if input.version < 0 || !(10..=500).contains(&input.reason.chars().count()) {
        return Err(invalid(
            "A current version and a reason of 10–500 characters are required",
        ));
    }
    if !matches!(input.requested_mode.as_str(), "STANDARD" | "MULTI_ROLE") {
        return Err(invalid("Unknown requested mode"));
    }
    if input.assignments.len() > 20
        || (input.requested_mode == "MULTI_ROLE" && input.assignments.is_empty())
    {
        return Err(invalid("Select between one and twenty planned workspaces"));
    }
    if input.requested_mode == "STANDARD" && !input.assignments.is_empty() {
        return Err(invalid(
            "Standard mode must not include combined assignments",
        ));
    }
    let (mut users, mut emails, mut modules) = (HashSet::new(), HashSet::new(), HashSet::new());
    for a in &mut input.assignments {
        a.label = a.label.trim().to_owned();
        a.planned_email = a.planned_email.trim().to_ascii_lowercase();
        if a.label.is_empty()
            || a.label.chars().count() > 80
            || a.label.chars().any(char::is_control)
        {
            return Err(invalid("Provide a workspace name of 1–80 characters"));
        }
        if let Some(id) = a.staff_user_id {
            if !users.insert(id) || !a.planned_email.is_empty() {
                return Err(invalid(
                    "An existing employee may appear only once; leave planned email blank",
                ));
            }
        } else if !a.planned_email.is_empty() {
            let email = &a.planned_email;
            let valid = email.split_once('@').is_some_and(|(local, domain)| {
                !local.is_empty()
                    && domain.contains('.')
                    && !domain.contains('@')
                    && !domain.starts_with('.')
                    && !domain.ends_with('.')
            });
            if !valid
                || email.len() > 254
                || !email.is_ascii()
                || email.chars().any(|c| c.is_control() || c.is_whitespace())
                || !emails.insert(email.clone())
            {
                return Err(invalid("Provide a valid, unique planned work email"));
            }
        }
        for key in &a.modules {
            if !ALL_KEYS.contains(&key.as_str()) || !modules.insert(key.clone()) {
                return Err(invalid("Unknown or duplicate module assignment"));
            }
        }
    }
    Ok(())
}

fn require_admin(admin: &WebAdmin) -> Result<(), AppError> {
    admin.require("plant.view")?;
    admin.require("user.view")?;
    admin.require("plant_owners.manage")
}

fn response(version: i64, mode: String, assignments: Value) -> Value {
    json!({
        "version": version, "requested_mode": mode, "assignments": assignments,
        "effective_mode": "STANDARD", "activation_available": false,
        "modules": ALL_KEYS.iter().zip(ALL_LABELS.iter()).map(|(key,label)| json!({"key":key,"label":label})).collect::<Vec<_>>()
    })
}

pub async fn get_draft(
    State(state): State<AppState>,
    admin: WebAdmin,
    Path(plant): Path<Uuid>,
) -> Result<Json<Value>, AppError> {
    require_admin(&admin)?;
    let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM rmc_plants WHERE id=$1)")
        .bind(plant)
        .fetch_one(&state.db)
        .await?;
    if !exists {
        return Err(AppError::NotFound("Plant not found".into()));
    }
    let row: Option<(i64, String, Value)> = sqlx::query_as(
        "SELECT version,requested_mode,assignments FROM plant_staff_workspace_drafts WHERE plant_id=$1",
    )
    .bind(plant)
    .fetch_optional(&state.db)
    .await?;
    let (version, mode, assignments) = row.unwrap_or((0, "STANDARD".into(), json!([])));
    Ok(Json(response(version, mode, assignments)))
}

pub async fn save_draft(
    State(state): State<AppState>,
    admin: WebAdmin,
    Path(plant): Path<Uuid>,
    Json(mut input): Json<SaveDraft>,
) -> Result<Json<Value>, AppError> {
    require_admin(&admin)?;
    validate(&mut input)?;
    let mut tx = state.db.begin().await?;
    // Serialize edits even before a draft exists. No effective staff grants are modified.
    let active: Option<bool> =
        sqlx::query_scalar("SELECT is_active FROM rmc_plants WHERE id=$1 FOR UPDATE")
            .bind(plant)
            .fetch_optional(&mut *tx)
            .await?;
    if active != Some(true) {
        return Err(AppError::Conflict(
            "Select an active registered plant".into(),
        ));
    }
    let authorized: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM control_center_access a JOIN control_center_sessions s ON s.user_id=a.user_id JOIN users u ON u.id=a.user_id WHERE a.user_id=$1 AND a.approved AND u.is_active AND u.role='central_admin' AND s.token_hash=$2 AND s.revoked_at IS NULL AND s.expires_at>clock_timestamp() AND ARRAY['plant.view','user.view','plant_owners.manage']::text[] <@ a.permissions)",
    )
    .bind(admin.user_id)
    .bind(&admin.token_hash)
    .fetch_one(&mut *tx)
    .await?;
    if !authorized {
        return Err(AppError::Forbidden(
            "Current Central Admin permission required".into(),
        ));
    }
    let current: Option<i64> =
        sqlx::query_scalar("SELECT version FROM plant_staff_workspace_drafts WHERE plant_id=$1")
            .bind(plant)
            .fetch_optional(&mut *tx)
            .await?;
    if current.unwrap_or(0) != input.version {
        return Err(AppError::Conflict(
            "Configuration changed. Reload before editing".into(),
        ));
    }
    for a in &input.assignments {
        if let Some(id) = a.staff_user_id {
            let valid: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM plant_staff ps JOIN users u ON u.id=ps.user_id WHERE ps.plant_id=$1 AND ps.user_id=$2 AND ps.removed_at IS NULL AND u.is_active AND u.role=ps.role AND ps.role IN ('dispatcher','operator','supervisor','accountant','quality_engineer','fleet_manager','store_manager') AND ((ps.is_active AND ps.employment_status='ACTIVE') OR (ps.employment_status='PENDING' AND ps.invitation_expires_at>clock_timestamp())))",
            )
            .bind(plant)
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
            if !valid {
                return Err(AppError::Conflict(
                    "An employee is no longer eligible for this plant".into(),
                ));
            }
        }
    }
    let next = input
        .version
        .checked_add(1)
        .ok_or_else(|| AppError::Conflict("Version limit reached".into()))?;
    let assignments = serde_json::to_value(&input.assignments)
        .map_err(|_| AppError::InternalError("Cannot serialize draft".into()))?;
    sqlx::query(
        "INSERT INTO plant_staff_workspace_drafts(plant_id,version,requested_mode,assignments,updated_by) VALUES($1,$2,$3,$4,$5) ON CONFLICT(plant_id) DO UPDATE SET version=EXCLUDED.version,requested_mode=EXCLUDED.requested_mode,assignments=EXCLUDED.assignments,updated_by=EXCLUDED.updated_by,updated_at=clock_timestamp()",
    )
    .bind(plant)
    .bind(next)
    .bind(&input.requested_mode)
    .bind(&assignments)
    .bind(admin.user_id)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata) VALUES($1,'control_center.staff_workspace_draft','rmc_plant',$2,$3)",
    )
    .bind(admin.user_id)
    .bind(plant)
    .bind(json!({"previous_version":current.unwrap_or(0),"version":next,"requested_mode":input.requested_mode,"workspace_count":input.assignments.len(),"reason":input.reason,"effective_mode":"STANDARD"}))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(response(next, input.requested_mode, assignments)))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn draft(keys: &[&str]) -> SaveDraft {
        SaveDraft {
            version: 0,
            requested_mode: "MULTI_ROLE".into(),
            reason: "Owner requested compact staffing".into(),
            assignments: vec![Assignment {
                staff_user_id: None,
                label: "Staff 1".into(),
                planned_email: "".into(),
                modules: keys.iter().map(|v| v.to_string()).collect(),
            }],
        }
    }
    #[test]
    fn complete_catalog_is_unique_and_accepted() {
        assert_eq!(ALL_KEYS.len(), ALL_LABELS.len());
        assert!(validate(&mut draft(&ALL_KEYS)).is_ok());
    }
    #[test]
    fn rejects_duplicate_and_unknown_keys() {
        assert!(validate(&mut draft(&["payroll", "payroll"])).is_err());
        assert!(validate(&mut draft(&["central_admin"])).is_err());
    }
    #[test]
    fn rejects_duplicate_identity_and_email() {
        let mut d = draft(&[]);
        d.assignments[0].planned_email = "Staff@example.com".into();
        let mut duplicate = d.assignments[0].clone();
        duplicate.planned_email = "staff@example.com".into();
        d.assignments.push(duplicate);
        assert!(validate(&mut d).is_err());
        let id = Uuid::new_v4();
        for a in &mut d.assignments {
            a.staff_user_id = Some(id);
            a.planned_email.clear();
        }
        assert!(validate(&mut d).is_err());
    }
    #[test]
    fn standard_cannot_retain_assignments_and_draft_cannot_activate() {
        let mut d = draft(&[]);
        d.requested_mode = "STANDARD".into();
        assert!(validate(&mut d).is_err());
        d.assignments.clear();
        assert!(validate(&mut d).is_ok());
        assert_eq!(
            response(1, d.requested_mode, json!([]))["activation_available"],
            json!(false)
        );
    }
}
