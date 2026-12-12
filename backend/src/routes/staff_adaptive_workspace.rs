//! First activation stage: explicit cross-role read-only collection access.
//! Never converts a staff account into an owner/admin or bypasses check_role.
use super::{staff_lifecycle, staff_workspace_drafts as drafts};
use crate::{
    auth::{account_sessions::header_session_jti, control_center::WebAdmin, AuthUser},
    error::AppError,
    state::AppState,
};
use axum::{
    extract::{Path, State},
    http::HeaderMap,
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{PgPool, Postgres, Transaction};
use std::collections::HashSet;
use uuid::Uuid;

pub const SUPPORTED: [&str; 20] = super::staff_module_permissions::ALL_KEYS;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum AdaptiveAction {
    AcknowledgeIncident,
    StartProduction,
    CompleteProduction,
    RecordProductionBatch,
    InventoryAdjust,
    FleetStatus,
    DispatchAdvance,
}

impl AdaptiveAction {
    pub(crate) const ALL: [Self; 7] = [
        Self::AcknowledgeIncident,
        Self::StartProduction,
        Self::CompleteProduction,
        Self::RecordProductionBatch,
        Self::InventoryAdjust,
        Self::FleetStatus,
        Self::DispatchAdvance,
    ];

    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::AcknowledgeIncident => "incidents.acknowledge",
            Self::StartProduction => "production.start",
            Self::CompleteProduction => "production.complete",
            Self::RecordProductionBatch => "production.batch",
            Self::InventoryAdjust => "inventory.adjust",
            Self::FleetStatus => "fleet.status",
            Self::DispatchAdvance => "dispatch.advance",
        }
    }

    pub(crate) const fn module(self) -> &'static str {
        match self {
            Self::AcknowledgeIncident => "incidents",
            Self::StartProduction | Self::CompleteProduction | Self::RecordProductionBatch => {
                "production_queue"
            }
            Self::InventoryAdjust => "material_inventory",
            Self::FleetStatus => "fleet_availability",
            Self::DispatchAdvance => "dispatch_queue",
        }
    }

    pub(crate) const fn operational_role(self) -> &'static str {
        match self {
            Self::AcknowledgeIncident => "supervisor",
            Self::StartProduction | Self::CompleteProduction | Self::RecordProductionBatch => {
                "operator"
            }
            Self::InventoryAdjust => "store_manager",
            Self::FleetStatus => "fleet_manager",
            Self::DispatchAdvance => "dispatcher",
        }
    }

    pub(crate) const fn accepts_legacy_allocation(self) -> bool {
        matches!(self, Self::AcknowledgeIncident)
    }

    pub(crate) const fn eligible_roles(self) -> &'static [&'static str] {
        staff_lifecycle::ROLES
    }

    pub(crate) fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.id() == id)
    }
}

pub(crate) fn collection_module(kind: &str) -> Option<&'static str> {
    match kind {
        "dispatch" => Some("dispatch_queue"),
        "production" => Some("production_queue"),
        "quality" => Some("quality_register"),
        "fleet" => Some("fleet_availability"),
        "inventory" => Some("material_inventory"),
        "invoices" | "ledger" => Some("billing_ledger"),
        "challans" => Some("challan_gate_pass"),
        "payroll" => Some("payroll"),
        "mix-designs" => Some("mix_designs"),
        "diesel" => Some("diesel_ledger"),
        "suppliers" => Some("suppliers"),
        "purchases" => Some("purchases"),
        "quotations" => Some("quotations"),
        "expenses" => Some("expenses"),
        "rate-cards" => Some("rate_cards"),
        "workforce" => Some("workforce"),
        "incidents" => Some("incidents"),
        "reports" => Some("plant_reports"),
        "driver-roster" => Some("driver_roster"),
        "employees" => Some("employee_master"),
        _ => None,
    }
}

// Keep the membership predicate shared by metadata and every data query.
// Role equality remains the canonical employment role, not a synthetic role.
// Do not accept a client plant ID or a caller-supplied SQL fragment.
macro_rules! approved_membership {
    () => {
        r#"
    FROM plant_staff_adaptive_workspaces w
    JOIN plant_staff_adaptive_owner_approvals a ON a.plant_id=w.plant_id
        AND a.draft_version=w.draft_version AND a.user_id=w.user_id
        AND a.owner_id=w.owner_id AND a.assignment_id=w.assignment_id AND a.modules=w.modules
        AND a.actions=w.actions AND a.operational_roles=w.operational_roles
        AND a.default_operational_role IS NOT DISTINCT FROM w.default_operational_role
    JOIN plant_staff ps ON ps.plant_id=w.plant_id AND ps.user_id=w.user_id
        AND ps.assignment_id=w.assignment_id
    JOIN users u ON u.id=ps.user_id
    JOIN rmc_plants p ON p.id=w.plant_id AND p.owner_id=w.owner_id
    JOIN users owner ON owner.id=p.owner_id
    WHERE ps.role=u.role
      AND u.is_active AND u.work_email_verified_at IS NOT NULL
      AND ps.is_active AND ps.removed_at IS NULL AND ps.employment_status='ACTIVE'
      AND p.is_active AND owner.is_active AND owner.role IN ('owner','plant_owner')
      AND commercial_annual_allowed(w.plant_id)
      AND (NOT EXISTS(SELECT 1 FROM commercial_live_entitlements ce
                    WHERE ce.plant_id=w.plant_id AND ce.subscription_id IS NOT NULL)
           OR (SELECT count(*) FROM plant_staff_adaptive_workspaces cw
                    WHERE cw.plant_id=w.plant_id)<=3)
      AND EXISTS(SELECT 1 FROM plant_listing_requests r
          WHERE r.plant_id=p.id AND r.status='APPROVED')
      AND EXISTS(SELECT 1 FROM user_totp_credentials t
          WHERE t.user_id=u.id AND t.is_enabled)
      AND NOT EXISTS(SELECT 1 FROM plant_staff_module_permissions g
          WHERE g.plant_id=w.plant_id AND g.user_id=w.user_id
          AND g.module_key=ANY(w.modules) AND NOT g.can_view)
"#
    };
}

pub(crate) const ACTIVE_SCOPE: &str =
    concat!(approved_membership!(), " AND w.user_id=$1 AND u.role=$2");
pub(crate) const PLANT_SCOPE: &str = concat!(approved_membership!(), " AND w.plant_id=$1");

pub(crate) const ACTIVE_OPERATIONAL_ROLE: &str = r#"
    COALESCE((SELECT ctx.active_role FROM plant_staff_adaptive_operational_sessions ctx
              WHERE ctx.plant_id=w.plant_id AND ctx.user_id=w.user_id
                AND ctx.session_jti=u.active_session_jti AND ctx.active_role=ANY(w.operational_roles)),
             w.default_operational_role)
"#;

#[derive(Serialize, sqlx::FromRow)]
pub struct EffectiveWorkspace {
    plant_id: Uuid,
    label: String,
    version: i64,
    modules: Vec<String>,
    actions: Vec<String>,
    operational_roles: Vec<String>,
    default_operational_role: Option<String>,
    active_operational_role: Option<String>,
}

pub async fn effective(
    db: &PgPool,
    user: &AuthUser,
) -> Result<Option<EffectiveWorkspace>, AppError> {
    if !staff_lifecycle::ROLES.contains(&user.role.as_str()) {
        return Ok(None);
    }
    let query = format!(
        "SELECT w.plant_id,w.label,w.draft_version AS version,w.modules,w.actions,
         w.operational_roles,w.default_operational_role,
         {ACTIVE_OPERATIONAL_ROLE} AS active_operational_role {ACTIVE_SCOPE}"
    );
    Ok(sqlx::query_as(&query)
        .bind(user.user_id)
        .bind(&user.role)
        .fetch_optional(db)
        .await?)
}

// Activation takes the plant lock before touching staff or workspaces.
// Follow the same order before acquiring any workspace row lock.
async fn lock_operational_scope(
    tx: &mut Transaction<'_, Postgres>,
    plant: Uuid,
    user: Uuid,
    session: Uuid,
) -> Result<(), AppError> {
    if sqlx::query_scalar::<_, Uuid>("SELECT id FROM rmc_plants WHERE id=$1 FOR SHARE")
        .bind(plant)
        .fetch_optional(&mut **tx)
        .await?
        .is_none()
    {
        return Err(AppError::Forbidden(
            "Current approved workspace required".into(),
        ));
    }
    if sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM users WHERE id=$1 AND is_active AND active_session_jti=$2 FOR SHARE",
    )
    .bind(user)
    .bind(session)
    .fetch_optional(&mut **tx)
    .await?
    .is_none()
    {
        return Err(AppError::Forbidden(
            "Current signed session required".into(),
        ));
    }
    Ok(())
}

// The caller holds the business mutation transaction. Lock the exact
// approval, activation and membership so revocation serializes with the action.
pub(crate) async fn require_edit_action(
    tx: &mut Transaction<'_, Postgres>,
    user: &AuthUser,
    plant: Uuid,
    session: Uuid,
    action: AdaptiveAction,
) -> Result<(i64, Option<String>), AppError> {
    if !action.eligible_roles().contains(&user.role.as_str()) {
        return Err(AppError::Forbidden(
            "Explicit adaptive action approval required".into(),
        ));
    }
    lock_operational_scope(tx, plant, user.user_id, session).await?;
    let query = format!(
        "SELECT w.draft_version {ACTIVE_SCOPE}
        AND w.plant_id=$3 AND $4=ANY(w.actions) AND $5=ANY(w.modules)
        AND u.active_session_jti=$6
        AND NOT EXISTS(SELECT 1 FROM plant_staff_module_permissions g
          WHERE g.plant_id=w.plant_id AND g.user_id=w.user_id
          AND g.module_key=$5 AND NOT g.can_edit)
        FOR SHARE OF w,a,ps,u,p,owner"
    );
    let version = sqlx::query_scalar(&query)
        .bind(user.user_id)
        .bind(&user.role)
        .bind(plant)
        .bind(action.id())
        .bind(action.module())
        .bind(session)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or_else(|| AppError::Forbidden("Explicit adaptive action approval required".into()))?;
    let operational_role: Option<String> = sqlx::query_scalar(&format!(
        "SELECT {ACTIVE_OPERATIONAL_ROLE} {ACTIVE_SCOPE} AND w.plant_id=$3"
    ))
    .bind(user.user_id)
    .bind(&user.role)
    .bind(plant)
    .fetch_one(&mut **tx)
    .await?;
    let role_granted = operational_role.as_deref().map_or_else(
        || action.accepts_legacy_allocation(),
        |role| role == action.operational_role(),
    );
    if !role_granted {
        return Err(AppError::Forbidden(
            "Approved operational context required".into(),
        ));
    }
    Ok((version, operational_role))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SwitchOperationalRole {
    version: i64,
    role: String,
}

pub async fn switch_operational_role(
    State(state): State<AppState>,
    auth: AuthUser,
    headers: HeaderMap,
    Json(body): Json<SwitchOperationalRole>,
) -> Result<Json<Value>, AppError> {
    if !staff_lifecycle::ROLES.contains(&auth.role.as_str())
        || !staff_lifecycle::ROLES.contains(&body.role.as_str())
    {
        return Err(AppError::Forbidden(
            "Operational role is unavailable".into(),
        ));
    }
    let session = header_session_jti(&headers, &state.config.jwt_secret, auth.user_id)?;
    let mut tx = state.db.begin().await?;
    let plant: Uuid =
        sqlx::query_scalar("SELECT plant_id FROM plant_staff_adaptive_workspaces WHERE user_id=$1")
            .bind(auth.user_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| AppError::Forbidden("Current approved workspace required".into()))?;
    lock_operational_scope(&mut tx, plant, auth.user_id, session).await?;
    let _: Uuid = sqlx::query_scalar(&format!(
        "SELECT w.plant_id {ACTIVE_SCOPE}
        AND w.draft_version=$3 AND $4=ANY(w.operational_roles)
        AND u.active_session_jti=$5 AND w.plant_id=$6
        FOR UPDATE OF w FOR SHARE OF a,ps,u,p,owner"
    ))
    .bind(auth.user_id)
    .bind(&auth.role)
    .bind(body.version)
    .bind(&body.role)
    .bind(session)
    .bind(plant)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::Forbidden("Current approved operational role required".into()))?;
    let previous: String = sqlx::query_scalar(&format!(
        "SELECT {ACTIVE_OPERATIONAL_ROLE} {ACTIVE_SCOPE} AND w.plant_id=$3"
    ))
    .bind(auth.user_id)
    .bind(&auth.role)
    .bind(plant)
    .fetch_one(&mut *tx)
    .await?;
    if previous != body.role {
        sqlx::query(
            "INSERT INTO plant_staff_adaptive_operational_sessions (plant_id,user_id,session_jti,active_role)
             VALUES($1,$2,$3,$4) ON CONFLICT (plant_id,user_id)
             DO UPDATE SET session_jti=EXCLUDED.session_jti,active_role=EXCLUDED.active_role",
        )
        .bind(plant)
        .bind(auth.user_id)
        .bind(session)
        .bind(&body.role)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
             VALUES($1,'adaptive.operational_role.switch','rmc_plant',$2,$3)",
        )
        .bind(auth.user_id)
        .bind(plant.to_string())
        .bind(json!({"plant_id":plant,"workspace_version":body.version,
            "canonical_role":auth.role,"previous_operational_role":previous,
            "operational_role":body.role,"result":"success"}))
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(Json(json!({"active_operational_role":body.role})))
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
        if !drafts::valid_operational_roles(a) {
            return Err(AppError::Conflict(
                "Invalid operational roles, default, or action role".into(),
            ));
        }
        if !drafts::valid_actions(&a.modules, &a.actions) {
            return Err(AppError::Conflict(
                "Unsupported action or missing corresponding module".into(),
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

async fn eligible_assignment(
    tx: &mut Transaction<'_, Postgres>,
    plant: Uuid,
    user: Uuid,
    modules: &[String],
    actions: &[String],
) -> Result<Uuid, AppError> {
    let edit_modules: Vec<&str> = actions
        .iter()
        .filter_map(|id| AdaptiveAction::from_id(id))
        .map(AdaptiveAction::module)
        .collect();
    let assignment: Option<Uuid> = sqlx::query_scalar(
        "SELECT ps.assignment_id FROM plant_staff ps JOIN users u ON u.id=ps.user_id
        WHERE ps.plant_id=$1 AND ps.user_id=$2 AND u.is_active AND u.role=ps.role
        AND ps.role IN ('dispatcher','operator','supervisor','accountant','quality_engineer','fleet_manager','store_manager')
        AND ps.is_active AND ps.removed_at IS NULL
        AND ps.employment_status='ACTIVE' AND u.work_email_verified_at IS NOT NULL
        AND EXISTS(SELECT 1 FROM user_totp_credentials t WHERE t.user_id=u.id AND t.is_enabled)
        AND NOT EXISTS(SELECT 1 FROM plant_staff_module_permissions g
            WHERE g.plant_id=ps.plant_id AND g.user_id=ps.user_id
            AND g.module_key=ANY($3) AND NOT g.can_view)
        AND NOT EXISTS(SELECT 1 FROM plant_staff_module_permissions g
            WHERE g.plant_id=ps.plant_id AND g.user_id=ps.user_id
            AND g.module_key=ANY($4) AND NOT g.can_edit)
        AND NOT EXISTS(SELECT 1 FROM plant_staff other WHERE other.user_id=u.id
            AND other.plant_id<>ps.plant_id AND other.removed_at IS NULL)
        FOR UPDATE OF u,ps",
    ).bind(plant).bind(user).bind(modules).bind(edit_modules)
        .fetch_optional(&mut **tx).await?;
    assignment.ok_or_else(|| {
        AppError::Conflict(
            "Active verified employee, MFA and no conflicting owner permission denial required"
                .into(),
        )
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnerDecision {
    version: i64,
    approve: bool,
    reason: String,
}

async fn require_owner(
    tx: &mut Transaction<'_, Postgres>,
    auth: &AuthUser,
    plant: Uuid,
) -> Result<(), AppError> {
    if !matches!(auth.role.as_str(), "owner" | "plant_owner") {
        return Err(AppError::Forbidden("Plant owner required".into()));
    }
    let owner = drafts::lock_plant(tx, plant, drafts::PlantLock::Exclusive).await?;
    let mfa: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM user_totp_credentials WHERE user_id=$1 AND is_enabled)",
    )
    .bind(auth.user_id)
    .fetch_one(&mut **tx)
    .await?;
    if owner != auth.user_id || !mfa {
        return Err(AppError::Forbidden(
            "Current plant owner with authenticator MFA required".into(),
        ));
    }
    Ok(())
}

pub async fn owner_review(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(plant): Path<Uuid>,
) -> Result<Json<Value>, AppError> {
    let mut tx = state.db.begin().await?;
    require_owner(&mut tx, &auth, plant).await?;
    let row: Option<(i64, String, Value)> = sqlx::query_as(
        "SELECT version,requested_mode,assignments FROM plant_staff_workspace_drafts WHERE plant_id=$1",
    )
    .bind(plant)
    .fetch_optional(&mut *tx)
    .await?;
    let (version, mode, assignments) = row.unwrap_or((0, "STANDARD".into(), json!([])));
    let active: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM plant_staff_adaptive_workspaces WHERE plant_id=$1",
    )
    .bind(plant)
    .fetch_one(&mut *tx)
    .await?;
    let approved: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM plant_staff_adaptive_owner_approvals WHERE plant_id=$1 AND draft_version=$2",
    )
    .bind(plant)
    .bind(version)
    .fetch_one(&mut *tx)
    .await?;
    let employees: Value = sqlx::query_scalar(
        "SELECT COALESCE(jsonb_agg(jsonb_build_object('id',u.id,'name',u.full_name,'role',ps.role)), '[]'::jsonb)
        FROM plant_staff ps JOIN users u ON u.id=ps.user_id
        WHERE ps.plant_id=$1 AND ps.removed_at IS NULL",
    )
    .bind(plant)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(json!({
        "version":version,"requested_mode":mode,"assignments":assignments,
        "active_workspaces":active,"approved_workspaces":approved,"employees":employees
    })))
}

pub async fn owner_decision(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(plant): Path<Uuid>,
    headers: HeaderMap,
    Json(body): Json<OwnerDecision>,
) -> Result<Json<Value>, AppError> {
    let reason = body.reason.trim();
    if !(10..=500).contains(&reason.chars().count()) {
        return Err(AppError::BadRequest(
            "Provide a reason of 10–500 characters".into(),
        ));
    }
    let mut tx = state.db.begin().await?;
    require_owner(&mut tx, &auth, plant).await?;
    let session = header_session_jti(&headers, &state.config.jwt_secret, auth.user_id)?;
    let current = sqlx::query_scalar::<_, Uuid>(
        "SELECT u.id FROM users u JOIN user_totp_credentials t ON t.user_id=u.id
         WHERE u.id=$1 AND u.active_session_jti=$2 AND u.is_active
           AND u.role IN ('owner','plant_owner') AND t.is_enabled FOR SHARE OF u,t",
    )
    .bind(auth.user_id)
    .bind(session)
    .fetch_optional(&mut *tx)
    .await?;
    if current.is_none() {
        return Err(AppError::Forbidden("Current owner session required".into()));
    }
    let (mode, assignments) = drafts::locked_draft(&mut tx, plant, body.version).await?;
    if body.approve {
        if mode != "MULTI_ROLE" {
            return Err(AppError::Conflict("Select a multi-role draft first".into()));
        }
        validate_allocation(&assignments)?;
        let annual_allowed: bool = sqlx::query_scalar("SELECT commercial_annual_allowed($1)")
            .bind(plant)
            .fetch_one(&mut *tx)
            .await?;
        let managed: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM commercial_live_entitlements
             WHERE plant_id=$1 AND subscription_id IS NOT NULL)",
        )
        .bind(plant)
        .fetch_one(&mut *tx)
        .await?;
        if !annual_allowed || (managed && assignments.len() > 3) {
            return Err(AppError::Forbidden(
                "An active annual commercial subscription supports up to three approved multi-role staff accounts".into(),
            ));
        }
        for a in assignments {
            let user = a
                .staff_user_id
                .ok_or_else(|| AppError::Conflict("Employee not linked".into()))?;
            let assignment =
                eligible_assignment(&mut tx, plant, user, &a.modules, &a.actions).await?;
            sqlx::query(
                "INSERT INTO plant_staff_adaptive_owner_approvals
                (plant_id,draft_version,user_id,assignment_id,owner_id,modules,actions,
                 operational_roles,default_operational_role)
                VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9) ON CONFLICT DO NOTHING",
            )
            .bind(plant)
            .bind(body.version)
            .bind(user)
            .bind(assignment)
            .bind(auth.user_id)
            .bind(&a.modules)
            .bind(&a.actions)
            .bind(&a.operational_roles)
            .bind(&a.default_operational_role)
            .execute(&mut *tx)
            .await?;
        }
    } else {
        let affected: Vec<Uuid> = sqlx::query_scalar(
            "SELECT user_id FROM plant_staff_adaptive_workspaces WHERE plant_id=$1 ORDER BY user_id",
        )
        .bind(plant)
        .fetch_all(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM plant_staff_adaptive_owner_approvals WHERE plant_id=$1")
            .bind(plant)
            .execute(&mut *tx)
            .await?;
        for user in affected {
            revoke_sessions(&mut tx, user).await?;
        }
    }
    sqlx::query(
        "INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
        VALUES($1,'owner.staff_workspace_decision','rmc_plant',$2,$3)",
    )
    .bind(auth.user_id)
    .bind(plant.to_string())
    .bind(json!({"version":body.version,"approved":body.approve,"reason":reason}))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"success":true})))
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
        Some(drafts::lock_plant(&mut tx, plant, drafts::PlantLock::Exclusive).await?)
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
        let annual_allowed: bool = sqlx::query_scalar("SELECT commercial_annual_allowed($1)")
            .bind(plant)
            .fetch_one(&mut *tx)
            .await?;
        let managed: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM commercial_live_entitlements
             WHERE plant_id=$1 AND subscription_id IS NOT NULL)",
        )
        .bind(plant)
        .fetch_one(&mut *tx)
        .await?;
        if !annual_allowed || (managed && assignments.len() > 3) {
            return Err(AppError::Forbidden(
                "An active annual commercial subscription supports up to three approved multi-role staff accounts".into(),
            ));
        }
        for a in assignments {
            let user = a
                .staff_user_id
                .ok_or_else(|| AppError::Conflict("Employee not linked".into()))?;
            let assignment =
                eligible_assignment(&mut tx, plant, user, &a.modules, &a.actions).await?;
            let approved: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM plant_staff_adaptive_owner_approvals
                WHERE plant_id=$1 AND draft_version=$2 AND user_id=$3
                AND owner_id=$4 AND assignment_id=$5 AND modules=$6 AND actions=$7
                AND operational_roles=$8 AND default_operational_role IS NOT DISTINCT FROM $9)",
            )
            .bind(plant)
            .bind(body.version)
            .bind(user)
            .bind(owner)
            .bind(assignment)
            .bind(&a.modules)
            .bind(&a.actions)
            .bind(&a.operational_roles)
            .bind(&a.default_operational_role)
            .fetch_one(&mut *tx)
            .await?;
            if !approved {
                return Err(AppError::Forbidden(
                    "Plant owner must approve this exact saved allocation first".into(),
                ));
            }
            ready.push((user, assignment, owner, a));
            affected.push(user);
        }
    }
    sqlx::query("DELETE FROM plant_staff_adaptive_workspaces WHERE plant_id=$1")
        .bind(plant)
        .execute(&mut *tx)
        .await?;
    for (user, assignment, owner, allocation) in &ready {
        sqlx::query(
            "INSERT INTO plant_staff_adaptive_workspaces
            (plant_id,user_id,assignment_id,owner_id,draft_version,label,modules,activated_by,actions,
             operational_roles,default_operational_role)
            VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)",
        )
        .bind(plant)
        .bind(user)
        .bind(assignment)
        .bind(owner)
        .bind(body.version)
        .bind(&allocation.label)
        .bind(&allocation.modules)
        .bind(admin.user_id)
        .bind(&allocation.actions)
        .bind(&allocation.operational_roles)
        .bind(&allocation.default_operational_role)
        .execute(&mut *tx)
        .await?;
    }
    let has_actions = ready.iter().any(|(_, _, _, a)| !a.actions.is_empty());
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
        "access":if has_actions {"EXPLICIT_ACTIONS"} else {"READ_ONLY"},"affected_users":affected
    }))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(
        json!({"success":true,"effective_mode":if !body.enabled {"STANDARD"} else if has_actions {"MULTI_ROLE_ACTIONS"} else {"MULTI_ROLE_READ_ONLY"},"version":next}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn incident_action_is_explicit_and_limited_to_operational_staff() {
        let action = AdaptiveAction::AcknowledgeIncident;
        assert_eq!(AdaptiveAction::from_id(action.id()), Some(action));
        assert_eq!(action.module(), "incidents");
        assert_eq!(AdaptiveAction::from_id("incidents.resolve"), None);
        assert!(action.eligible_roles().contains(&"accountant"));
        for role in [
            "owner",
            "plant_owner",
            "admin",
            "central_admin",
            "authority",
            "customer",
            "driver",
        ] {
            assert!(!action.eligible_roles().contains(&role), "{role}");
        }
    }

    fn assignment(modules: &[&str]) -> drafts::Assignment {
        drafts::Assignment {
            staff_user_id: Some(Uuid::new_v4()),
            label: "Fixture".into(),
            planned_email: String::new(),
            modules: modules.iter().map(|s| s.to_string()).collect(),
            actions: vec![],
            operational_roles: vec![],
            default_operational_role: None,
        }
    }
    #[test]
    fn only_explicit_read_only_collections_are_supported() {
        assert_eq!(collection_module("ledger"), Some("billing_ledger"));
        assert_eq!(collection_module("quality"), Some("quality_register"));
        for kind in ["kyc", "users", "drivers", "plants", "approve"] {
            assert!(collection_module(kind).is_none());
        }
        assert!(validate_allocation(&[assignment(&SUPPORTED)]).is_ok());
        assert!(validate_allocation(&[assignment(&["unknown"])]).is_err());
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
