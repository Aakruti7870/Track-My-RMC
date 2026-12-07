//! Central Admin planning only. No login, role, permission or session is changed.
use super::{
    staff_adaptive_workspace::AdaptiveAction,
    staff_module_permissions::{ALL_KEYS, ALL_LABELS},
};
use crate::{auth::control_center::WebAdmin, error::AppError, state::AppState};
use axum::{
    extract::{Path, State},
    http::HeaderMap,
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{Postgres, Transaction};
use std::collections::HashSet;
use uuid::Uuid;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Assignment {
    pub(crate) staff_user_id: Option<Uuid>,
    pub(crate) label: String,
    pub(crate) planned_email: String,
    pub(crate) modules: Vec<String>,
    #[serde(default)]
    pub(crate) actions: Vec<String>,
    #[serde(default)]
    pub(crate) operational_roles: Vec<String>,
    #[serde(default)]
    pub(crate) default_operational_role: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveDraft {
    version: i64,
    requested_mode: String,
    assignments: Vec<Assignment>,
    reason: String,
}

pub(crate) fn valid_operational_roles(assignment: &Assignment) -> bool {
    let mut seen = HashSet::new();
    let roles_valid = assignment.operational_roles.iter().all(|role| {
        super::staff_lifecycle::ROLES.contains(&role.as_str()) && seen.insert(role.as_str())
    });
    let default_valid = match &assignment.default_operational_role {
        Some(role) => seen.contains(role.as_str()),
        None => seen.is_empty(),
    };
    roles_valid
        && default_valid
        && assignment.actions.iter().all(|id| {
            AdaptiveAction::from_id(id).is_some_and(|action| {
                (seen.is_empty() && action.accepts_legacy_allocation())
                    || seen.contains(action.operational_role())
            })
        })
}

pub(crate) fn valid_actions(modules: &[String], actions: &[String]) -> bool {
    let mut seen = HashSet::new();
    actions.iter().all(|id| {
        AdaptiveAction::from_id(id).is_some_and(|action| {
            modules.iter().any(|module| module == action.module()) && seen.insert(action)
        })
    })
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
        if !valid_operational_roles(a) {
            return Err(invalid(
                "Invalid operational roles, default, or action role",
            ));
        }
        if !valid_actions(&a.modules, &a.actions) {
            return Err(invalid(
                "Unsupported action or missing corresponding module",
            ));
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
        "effective_mode": "STANDARD", "activation_available": true,
        "activation_modules": super::staff_adaptive_workspace::SUPPORTED,
        "activation_actions": AdaptiveAction::ALL.map(AdaptiveAction::id),
        "modules": ALL_KEYS.iter().zip(ALL_LABELS.iter()).map(|(key,label)| json!({"key":key,"label":label})).collect::<Vec<_>>()
    })
}

async fn describe(
    state: &AppState,
    admin: &WebAdmin,
    plant: Uuid,
    version: i64,
    mode: String,
    assignments: Value,
) -> Result<Json<Value>, AppError> {
    let (active, active_actions): (i64, bool) = sqlx::query_as(
        "SELECT COUNT(*),COALESCE(bool_or(cardinality(actions)>0),FALSE)
        FROM plant_staff_adaptive_workspaces WHERE plant_id=$1",
    )
    .bind(plant)
    .fetch_one(&state.db)
    .await?;
    let approved: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM plant_staff_adaptive_owner_approvals WHERE plant_id=$1 AND draft_version=$2",
    )
    .bind(plant)
    .bind(version)
    .fetch_one(&state.db)
    .await?;
    let expected = assignments.as_array().map_or(0, Vec::len);
    let mut data = response(version, mode, assignments);
    data["owner_approved"] = json!(expected > 0 && approved as usize == expected);
    data["active_workspaces"] = json!(active);
    data["effective_mode"] = json!(if active_actions {
        "MULTI_ROLE_ACTIONS"
    } else if active > 0 {
        "MULTI_ROLE_READ_ONLY"
    } else {
        "STANDARD"
    });
    let live: Vec<Value> = sqlx::query_scalar(&format!(
        "SELECT jsonb_build_object('user_id',w.user_id,'label',w.label,'version',w.draft_version,
            'modules',w.modules,'actions',w.actions,'operational_roles',w.operational_roles,
            'default_role',w.default_operational_role,'canonical_role',u.role)
         {} ORDER BY w.label,w.user_id",
        super::staff_adaptive_workspace::PLANT_SCOPE
    ))
    .bind(plant)
    .fetch_all(&state.db)
    .await?;
    data["live_allocations"] = json!(live);
    let denials: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('user_id',g.user_id,'module',g.module_key,
            'view',g.can_view,'edit',g.can_edit)
         FROM plant_staff_module_permissions g JOIN plant_staff ps
         ON ps.plant_id=g.plant_id AND ps.user_id=g.user_id
         WHERE g.plant_id=$1 AND ps.removed_at IS NULL AND (NOT g.can_view OR NOT g.can_edit)
         ORDER BY g.user_id,g.module_key",
    )
    .bind(plant)
    .fetch_all(&state.db)
    .await?;
    data["explicit_denials"] = json!(denials);
    if admin.require("audit.view").is_ok() {
        let history: Vec<Value> = sqlx::query_scalar(
            "SELECT jsonb_build_object('id',id,'action',action,'at',created_at,'actor',user_id,
                'version',metadata->'version','approved',metadata->'approved','enabled',metadata->'enabled')
             FROM audit_logs WHERE resource_type='rmc_plant' AND resource_id=$1
             AND action IN ('control_center.staff_workspace_draft','control_center.staff_workspace_register',
                 'owner.staff_workspace_decision','control_center.staff_workspace_activation')
             ORDER BY id DESC LIMIT 30",
        )
        .bind(plant.to_string())
        .fetch_all(&state.db)
        .await?;
        data["history"] = json!(history);
    }
    Ok(Json(data))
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
    describe(&state, &admin, plant, version, mode, assignments).await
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
    lock_admin(&mut tx, &admin, false).await?;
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
    .bind(plant.to_string())
    .bind(json!({"previous_version":current.unwrap_or(0),"version":next,"requested_mode":input.requested_mode,"workspace_count":input.assignments.len(),"reason":input.reason,"effective_mode":"STANDARD"}))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    describe(
        &state,
        &admin,
        plant,
        next,
        input.requested_mode,
        assignments,
    )
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegisterPlanned {
    version: i64,
    index: usize,
    full_name: String,
    role: String,
    reason: String,
}

pub(crate) async fn lock_admin(
    tx: &mut Transaction<'_, Postgres>,
    admin: &WebAdmin,
    fresh: bool,
) -> Result<(), AppError> {
    require_admin(admin)?;
    let allowed: Option<Uuid> = sqlx::query_scalar(
        "SELECT u.id FROM users u JOIN control_center_access a ON a.user_id=u.id
        JOIN control_center_sessions s ON s.user_id=u.id
        WHERE u.id=$1 AND u.is_active AND u.role='central_admin' AND a.approved
        AND ARRAY['plant.view','user.view','plant_owners.manage']::text[] <@ a.permissions
        AND s.token_hash=$2 AND s.revoked_at IS NULL AND s.expires_at>clock_timestamp()
        AND (NOT $3 OR s.created_at > clock_timestamp() - interval '15 minutes')
        AND EXISTS(SELECT 1 FROM user_totp_credentials t WHERE t.user_id=u.id AND t.is_enabled)
        FOR SHARE OF u,a,s",
    )
    .bind(admin.user_id)
    .bind(&admin.token_hash)
    .bind(fresh)
    .fetch_optional(&mut **tx)
    .await?;
    if allowed.is_none() {
        return Err(AppError::Forbidden(
            "An authorized admin MFA session is required; sign in again for sensitive changes"
                .into(),
        ));
    }
    Ok(())
}

pub(crate) enum PlantLock {
    Shared,
    Exclusive,
}

pub(crate) async fn lock_plant(
    tx: &mut Transaction<'_, Postgres>,
    plant: Uuid,
    lock: PlantLock,
) -> Result<Uuid, AppError> {
    let mode = match lock {
        PlantLock::Shared => "FOR SHARE OF p",
        PlantLock::Exclusive => "FOR UPDATE OF p",
    };
    let query = format!(
        "SELECT p.owner_id FROM rmc_plants p JOIN users u ON u.id=p.owner_id
        WHERE p.id=$1 AND p.is_active AND u.is_active AND u.role IN ('owner','plant_owner')
        AND EXISTS(SELECT 1 FROM plant_listing_requests r WHERE r.plant_id=p.id AND r.status='APPROVED')
        {mode}",
    );
    let owner: Option<Uuid> = sqlx::query_scalar(&query)
        .bind(plant)
        .fetch_optional(&mut **tx)
        .await?;
    owner
        .ok_or_else(|| AppError::Conflict("An active approved plant and owner are required".into()))
}

pub(crate) async fn locked_draft(
    tx: &mut Transaction<'_, Postgres>,
    plant: Uuid,
    version: i64,
) -> Result<(String, Vec<Assignment>), AppError> {
    let row: Option<(i64, String, Value)> = sqlx::query_as(
        "SELECT version,requested_mode,assignments FROM plant_staff_workspace_drafts
        WHERE plant_id=$1 FOR UPDATE",
    )
    .bind(plant)
    .fetch_optional(&mut **tx)
    .await?;
    let (current, mode, data) =
        row.ok_or_else(|| AppError::Conflict("Save the configuration draft first".into()))?;
    if current != version {
        return Err(AppError::Conflict(
            "Configuration changed. Reload before editing".into(),
        ));
    }
    let assignments = serde_json::from_value(data)
        .map_err(|_| AppError::InternalError("Invalid saved workspace draft".into()))?;
    Ok((mode, assignments))
}

pub async fn register_planned(
    State(state): State<AppState>,
    admin: WebAdmin,
    Path(plant): Path<Uuid>,
    headers: HeaderMap,
    Json(body): Json<RegisterPlanned>,
) -> Result<Json<Value>, AppError> {
    require_admin(&admin)?;
    let mut tx = state.db.begin().await?;
    lock_admin(&mut tx, &admin, false).await?;
    // The draft row serializes edits. Share the plant lock with regular invitations.
    lock_plant(&mut tx, plant, PlantLock::Shared).await?;
    let (mode, mut assignments) = locked_draft(&mut tx, plant, body.version).await?;
    if mode != "MULTI_ROLE" {
        return Err(AppError::Conflict("Select a multi-role draft".into()));
    }
    let assignment = assignments
        .get_mut(body.index)
        .ok_or_else(|| AppError::BadRequest("Unknown workspace".into()))?;
    if assignment.staff_user_id.is_some() || assignment.planned_email.is_empty() {
        return Err(AppError::Conflict(
            "Save an unregistered planned email first".into(),
        ));
    }
    let Json(invited) = super::staff_lifecycle::invite_in_tx(
        &mut tx,
        &admin.user,
        plant,
        super::staff_lifecycle::Invitation {
            email: assignment.planned_email.clone(),
            full_name: body.full_name,
            role: body.role,
            reason: body.reason.clone(),
        },
        Some(&headers),
    )
    .await?;
    let staff: Uuid = serde_json::from_value(invited["staff_user_id"].clone())
        .map_err(|_| AppError::InternalError("Invitation returned no employee".into()))?;
    assignment.staff_user_id = Some(staff);
    assignment.planned_email.clear();
    let next = body
        .version
        .checked_add(1)
        .ok_or_else(|| AppError::Conflict("Version limit reached".into()))?;
    let assignments = serde_json::to_value(assignments)
        .map_err(|_| AppError::InternalError("Cannot serialize draft".into()))?;
    sqlx::query(
        "UPDATE plant_staff_workspace_drafts SET version=$2,assignments=$3,updated_by=$4,
        updated_at=clock_timestamp() WHERE plant_id=$1",
    )
    .bind(plant)
    .bind(next)
    .bind(&assignments)
    .bind(admin.user_id)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
        VALUES($1,'control_center.staff_workspace_register','rmc_plant',$2,$3)",
    )
    .bind(admin.user_id)
    .bind(plant.to_string())
    .bind(json!({"version":next,"staff_user_id":staff,"reason":body.reason}))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(
        json!({"version":next,"staff_user_id":staff,"status":"PENDING"}),
    ))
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
                actions: vec![],
                operational_roles: vec![],
                default_operational_role: None,
            }],
        }
    }
    #[test]
    fn complete_catalog_is_unique_and_accepted() {
        assert_eq!(ALL_KEYS.len(), ALL_LABELS.len());
        assert!(validate(&mut draft(&ALL_KEYS)).is_ok());
    }
    #[test]
    fn explicit_actions_require_a_supported_module() {
        let mut d = draft(&["incidents"]);
        d.assignments[0].actions = vec!["incidents.acknowledge".into()];
        assert!(validate(&mut d).is_ok());
        d.assignments[0]
            .actions
            .push("incidents.acknowledge".into());
        assert!(validate(&mut d).is_err());
        d.assignments[0].actions = vec!["incidents.resolve".into()];
        assert!(validate(&mut d).is_err());
        d.assignments[0].actions = vec!["incidents.acknowledge".into()];
        d.assignments[0].modules = vec!["payroll".into()];
        assert!(validate(&mut d).is_err());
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
            response(1, d.requested_mode, json!([]))["effective_mode"],
            json!("STANDARD")
        );
    }
}
