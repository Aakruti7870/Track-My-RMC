//! Plant-scoped Dispatcher module delegation. Navigation is not authorization.
use crate::{auth::AuthUser, error::AppError, state::AppState};
use axum::{
    extract::{Path, State},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{PgConnection, PgPool, Row};
use uuid::Uuid;

pub const KEYS: [&str; 6] = [
    "dispatch_queue",
    "fleet_availability",
    "challan_gate_pass",
    "material_inventory",
    "billing_ledger",
    "payroll",
];
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grant {
    pub view: bool,
    pub edit: bool,
    pub approve: bool,
    #[serde(default)]
    pub create: bool,
    #[serde(default)]
    pub export: bool,
}
impl Grant {
    const fn new(view: bool, edit: bool, approve: bool) -> Self {
        Self {
            view,
            edit,
            approve,
            create: edit,
            export: false,
        }
    }
    pub(crate) fn valid(self) -> bool {
        (!self.edit || self.view)
            && (!self.approve || self.view)
            && (!self.create || self.view)
            && (!self.export || self.view)
    }
    pub(crate) fn within(self, ceiling: Self) -> bool {
        self.valid()
            && (!self.view || ceiling.view)
            && (!self.edit || ceiling.edit)
            && (!self.approve || ceiling.approve)
            && (!self.create || ceiling.create)
            && (!self.export || ceiling.export)
    }
    fn intersect(self, ceiling: Self) -> Self {
        let mut grant = Self::new(
            self.view && ceiling.view,
            self.view && self.edit && ceiling.edit,
            self.view && self.approve && ceiling.approve,
        );
        grant.create = self.view && self.create && ceiling.create;
        grant.export = self.view && self.export && ceiling.export;
        grant
    }
}
#[derive(Clone, Copy)]
pub enum Action {
    View,
    Edit,
    Approve,
    Create,
    Export,
}
impl Grant {
    fn permits(self, action: Action) -> bool {
        match action {
            Action::View => self.view,
            Action::Edit => self.edit,
            Action::Approve => self.approve,
            Action::Create => self.create,
            Action::Export => self.export,
        }
    }
}
pub fn dispatcher_ceiling(key: &str) -> Option<Grant> {
    match key {
        "dispatch_queue" | "fleet_availability" | "challan_gate_pass" => {
            Some(Grant::new(true, true, false))
        }
        "material_inventory" => Some(Grant::new(true, false, false)),
        "billing_ledger" | "payroll" => Some(Grant::new(false, false, false)),
        _ => None,
    }
}
// Policy bounds are independent from PostgreSQL overrides and never grant
// privileges beyond the existing Rust role checks.
pub const STAFF_ROLES: [&str; 8] = [
    "admin",
    "dispatcher",
    "operator",
    "supervisor",
    "accountant",
    "quality_engineer",
    "fleet_manager",
    "store_manager",
];
pub const ALL_KEYS: [&str; 20] = [
    "dispatch_queue",
    "fleet_availability",
    "challan_gate_pass",
    "material_inventory",
    "billing_ledger",
    "payroll",
    "production_queue",
    "quality_register",
    "mix_designs",
    "diesel_ledger",
    "suppliers",
    "purchases",
    "quotations",
    "expenses",
    "rate_cards",
    "workforce",
    "incidents",
    "plant_reports",
    "driver_roster",
    "employee_master",
];
pub fn known_module(key: &str) -> bool {
    ALL_KEYS.contains(&key)
}
pub(crate) const ALL_LABELS: [&str; 20] = [
    "Dispatch Queue",
    "Fleet Availability",
    "Challan & Gate Pass",
    "Material Inventory",
    "Billing & Ledger",
    "Payroll",
    "Production Queue",
    "Quality Register",
    "Mix Designs",
    "Diesel Ledger",
    "Suppliers",
    "Purchases",
    "Quotations",
    "Expenses",
    "Rate Cards",
    "Workforce & Attendance",
    "Incidents / SOS",
    "Plant Reports",
    "Drivers & Fleet Rosters",
    "Employee Master",
];
fn is_staff_role(role: &str) -> bool {
    STAFF_ROLES.contains(&role)
}
pub fn role_ceiling(role: &str, key: &str) -> Option<Grant> {
    if role == "dispatcher" {
        return dispatcher_ceiling(key);
    }
    if !is_staff_role(role) {
        return None;
    }
    let mut ceiling = match (role, key) {
        (
            "admin",
            "dispatch_queue" | "fleet_availability" | "challan_gate_pass" | "material_inventory"
            | "billing_ledger" | "payroll" | "production_queue" | "mix_designs" | "diesel_ledger"
            | "suppliers" | "purchases" | "quotations" | "expenses" | "rate_cards" | "workforce"
            | "incidents" | "driver_roster",
        ) => Grant::new(true, true, false),
        ("operator", "production_queue" | "challan_gate_pass") => Grant::new(true, true, false),
        (
            "operator",
            "material_inventory" | "fleet_availability" | "mix_designs" | "dispatch_queue"
            | "workforce" | "plant_reports",
        ) => Grant::new(true, false, false),
        (
            "supervisor",
            "production_queue" | "dispatch_queue" | "challan_gate_pass" | "material_inventory"
            | "workforce" | "incidents",
        ) => Grant::new(true, true, false),
        (
            "supervisor",
            "quality_register" | "mix_designs" | "fleet_availability" | "plant_reports",
        ) => Grant::new(true, false, false),
        ("accountant", "billing_ledger" | "payroll" | "quotations" | "expenses" | "rate_cards") => {
            Grant::new(true, true, false)
        }
        ("accountant", "workforce" | "plant_reports" | "employee_master" | "purchases") => {
            Grant::new(true, false, false)
        }
        ("quality_engineer", "quality_register" | "mix_designs" | "challan_gate_pass") => {
            Grant::new(true, true, false)
        }
        (
            "quality_engineer",
            "dispatch_queue" | "material_inventory" | "production_queue" | "plant_reports"
            | "workforce",
        ) => Grant::new(true, false, false),
        (
            "fleet_manager",
            "fleet_availability" | "dispatch_queue" | "diesel_ledger" | "driver_roster",
        ) => Grant::new(true, true, false),
        ("fleet_manager", "plant_reports" | "workforce") => Grant::new(true, false, false),
        ("store_manager", "material_inventory" | "suppliers" | "purchases" | "diesel_ledger") => {
            Grant::new(true, true, false)
        }
        ("store_manager", "plant_reports" | "workforce") => Grant::new(true, false, false),
        ("admin", "quality_register" | "plant_reports" | "employee_master") => {
            Grant::new(true, false, false)
        }
        _ => Grant::new(false, false, false),
    };
    if (key == "plant_reports" || (key == "payroll" && matches!(role, "accountant" | "admin")))
        && ceiling.view
    {
        ceiling.export = true;
    }
    if ALL_KEYS.contains(&key) {
        Some(ceiling)
    } else {
        None
    }
}
fn role_modules(role: &str) -> Vec<(&'static str, &'static str, Grant)> {
    ALL_KEYS
        .iter()
        .zip(ALL_LABELS.iter())
        .filter_map(|(key, label)| {
            let ceiling = role_ceiling(role, key)?;
            if role == "dispatcher" || ceiling.view {
                Some((*key, *label, ceiling))
            } else {
                None
            }
        })
        .collect()
}

#[derive(Serialize)]
pub struct ModuleGrant {
    key: &'static str,
    label: &'static str,
    #[serde(flatten)]
    effective: Grant,
    ceiling: Grant,
    overridden: bool,
}
#[derive(Deserialize)]
pub struct GrantEdit {
    pub key: String,
    pub view: bool,
    pub edit: bool,
    pub approve: bool,
    pub create: Option<bool>,
    pub export: Option<bool>,
}
impl GrantEdit {
    fn grant(&self) -> Grant {
        Grant {
            view: self.view,
            edit: self.edit,
            approve: self.approve,
            create: self.create.unwrap_or(self.edit),
            export: self.export.unwrap_or(false),
        }
    }
}
#[derive(Deserialize)]
pub struct ReplaceGrants {
    pub permissions: Vec<GrantEdit>,
}

async fn owned_plant(state: &AppState, owner: &AuthUser, plant_id: Uuid) -> Result<(), AppError> {
    if !matches!(owner.role.as_str(), "owner" | "plant_owner") {
        return Err(AppError::Forbidden(
            "Only the Plant Owner can manage staff access".into(),
        ));
    }
    let ok: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM rmc_plants WHERE id=$1 AND owner_id=$2 AND is_active=TRUE)",
    )
    .bind(plant_id)
    .bind(owner.user_id)
    .fetch_one(&state.db)
    .await?;
    if !ok {
        return Err(AppError::Forbidden(
            "Not the owner of this active plant".into(),
        ));
    }
    Ok(())
}
async fn active_staff_role<'e>(
    db: impl sqlx::PgExecutor<'e>,
    plant: Uuid,
    user: Uuid,
) -> Result<String, AppError> {
    let role: Option<String> = sqlx::query_scalar(
        "SELECT ps.role FROM plant_staff ps JOIN users u ON u.id=ps.user_id \
         JOIN rmc_plants p ON p.id=ps.plant_id \
         WHERE ps.plant_id=$1 AND ps.user_id=$2 AND ps.is_active=TRUE \
         AND ps.removed_at IS NULL AND ps.employment_status='ACTIVE' \
         AND u.is_active=TRUE AND u.role=ps.role AND p.is_active=TRUE",
    )
    .bind(plant)
    .bind(user)
    .fetch_optional(db)
    .await?;
    match role {
        Some(role) if is_staff_role(&role) => Ok(role),
        _ => Err(AppError::Forbidden(
            "Active plant staff assignment required".into(),
        )),
    }
}
async fn resolved(db: &PgPool, plant: Uuid, user: Uuid) -> Result<Vec<ModuleGrant>, AppError> {
    let role = active_staff_role(db, plant, user).await?;
    let rows = sqlx::query(
        "SELECT module_key,can_view,can_edit,can_approve,can_create,can_export FROM plant_staff_module_permissions \
         WHERE plant_id=$1 AND user_id=$2",
    )
    .bind(plant)
    .bind(user)
    .fetch_all(db)
    .await?;
    let modules = role_modules(&role);
    let mut result = Vec::with_capacity(modules.len());
    for (key, label, ceiling) in modules {
        let override_row = rows
            .iter()
            .find(|r| r.get::<String, _>("module_key") == *key);
        let override_grant = override_row.map(|r| Grant {
            view: r.get("can_view"),
            edit: r.get("can_edit"),
            approve: r.get("can_approve"),
            create: r.get("can_create"),
            export: r.get("can_export"),
        });
        result.push(ModuleGrant {
            key,
            label,
            effective: override_grant
                .unwrap_or(Grant::new(false, false, false))
                .intersect(ceiling),
            ceiling,
            overridden: override_row.is_some(),
        });
    }
    Ok(result)
}

pub(crate) async fn viewable_modules(
    state: &AppState,
    user: &AuthUser,
    plant: Uuid,
) -> Result<std::collections::HashSet<&'static str>, AppError> {
    if matches!(user.role.as_str(), "owner" | "plant_owner") {
        owned_plant(state, user, plant).await?;
        return Ok(ALL_KEYS.into_iter().collect());
    }
    Ok(resolved(&state.db, plant, user.user_id)
        .await?
        .into_iter()
        .filter(|g| g.effective.view)
        .map(|g| g.key)
        .collect())
}

/// To retain existing role gates, call *after* check_role and plant/order scope checks.
/// This helper restricts all eight plant staff roles; it does not elevate an existing role.
pub async fn require(
    state: &AppState,
    user: &AuthUser,
    plant: Uuid,
    module: &str,
    action: Action,
) -> Result<(), AppError> {
    if matches!(user.role.as_str(), "owner" | "plant_owner") {
        // Plant owner privileges must never escape the owner's active plant.
        return owned_plant(state, user, plant).await;
    }
    let mut db = state.db.acquire().await?;
    require_staff_permission(&mut db, user, plant, module, action).await
}

// Checks the active role and effective, owner-delegated module grant against the
// requested plant. Shared by API enforcement and database-backed regressions.
pub(crate) async fn require_staff_permission(
    db: &mut PgConnection,
    user: &AuthUser,
    plant: Uuid,
    module: &str,
    action: Action,
) -> Result<(), AppError> {
    if !is_staff_role(&user.role) {
        return Err(AppError::Forbidden(
            "Plant staff permission required for this module".into(),
        ));
    }
    let ceiling = role_ceiling(&user.role, module)
        .ok_or_else(|| AppError::Forbidden("Unknown module permission".into()))?;
    let active_role = active_staff_role(&mut *db, plant, user.user_id).await?;
    if active_role != user.role {
        return Err(AppError::Forbidden("Assigned plant role mismatch".into()));
    }
    let row: Option<(bool, bool, bool, bool, bool)> = sqlx::query_as(
        "SELECT can_view,can_edit,can_approve,can_create,can_export FROM plant_staff_module_permissions \
         WHERE plant_id=$1 AND user_id=$2 AND module_key=$3 FOR SHARE",
    )
    .bind(plant)
    .bind(user.user_id)
    .bind(module)
    .fetch_optional(db)
    .await?;
    let grant = row
        .map(|(v, e, a, c, x)| Grant {
            view: v,
            edit: e,
            approve: a,
            create: c,
            export: x,
        })
        .unwrap_or(Grant::new(false, false, false))
        .intersect(ceiling);
    if !grant.permits(action) {
        return Err(AppError::Forbidden(
            "This staff module permission is disabled".into(),
        ));
    }
    Ok(())
}
pub async fn require_order(
    state: &AppState,
    user: &AuthUser,
    order_id: Uuid,
    module: &str,
    action: Action,
) -> Result<(), AppError> {
    let plant: Uuid = sqlx::query_scalar("SELECT plant_id FROM orders WHERE id=$1")
        .bind(order_id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound("Order not found".into()))?;
    require(state, user, plant, module, action).await
}
pub async fn require_load(
    state: &AppState,
    user: &AuthUser,
    load_id: Uuid,
    module: &str,
    action: Action,
) -> Result<(), AppError> {
    let plant: Uuid = sqlx::query_scalar(
        "SELECT o.plant_id FROM order_loads l JOIN orders o ON o.id=l.order_id WHERE l.id=$1",
    )
    .bind(load_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound("Load not found".into()))?;
    require(state, user, plant, module, action).await
}
pub async fn get_mine(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<Value>, AppError> {
    if !is_staff_role(&user.role) {
        return Err(AppError::Forbidden(
            "Plant staff permission endpoint only".into(),
        ));
    }
    let plants: Vec<Uuid> = sqlx::query_scalar(
        "SELECT ps.plant_id FROM plant_staff ps JOIN rmc_plants p ON p.id=ps.plant_id \
        WHERE ps.user_id=$1 AND ps.is_active=TRUE AND ps.role=$2 AND p.is_active=TRUE ORDER BY ps.plant_id LIMIT 2"
    ).bind(user.user_id).bind(&user.role).fetch_all(&state.db).await?;
    if plants.len() != 1 {
        return Err(AppError::Forbidden(
            "Exactly one active plant staff assignment is required".into(),
        ));
    }
    Ok(Json(
        json!({"plant_id":plants[0],"role":user.role,"permissions":resolved(&state.db,plants[0],user.user_id).await?}),
    ))
}
pub async fn get_staff(
    State(state): State<AppState>,
    owner: AuthUser,
    Path((plant, staff)): Path<(Uuid, Uuid)>,
) -> Result<Json<Value>, AppError> {
    super::plant_staff_manager::require_manage_target(&state, &owner, plant, staff).await?;
    super::plant_staff_manager::require_capability(&state, &owner, plant, "permissions").await?;
    let role = active_staff_role(&state.db, plant, staff).await?;
    let mut permissions = resolved(&state.db, plant, staff).await?;
    if !matches!(owner.role.as_str(), "owner" | "plant_owner") {
        let limits:Value=sqlx::query_scalar("SELECT permission_limits FROM plant_staff_manager_delegations WHERE plant_id=$1 AND user_id=$2 AND revoked_at IS NULL")
            .bind(plant).bind(owner.user_id).fetch_one(&state.db).await?;
        for permission in &mut permissions {
            let limit = limits
                .get(permission.key)
                .cloned()
                .and_then(|v| serde_json::from_value::<Grant>(v).ok())
                .unwrap_or(Grant::new(false, false, false));
            permission.ceiling = permission.ceiling.intersect(limit);
        }
    }
    Ok(Json(
        json!({"plant_id":plant,"staff_user_id":staff,"role":role,"permissions":permissions}),
    ))
}
pub async fn replace_staff(
    State(state): State<AppState>,
    owner: AuthUser,
    Path((plant, staff)): Path<(Uuid, Uuid)>,
    Json(request): Json<ReplaceGrants>,
) -> Result<Json<Value>, AppError> {
    super::plant_staff_manager::require_manage_target(&state, &owner, plant, staff).await?;
    let mut tx = state.db.begin().await?;
    super::plant_staff_manager::lock_authorization(&mut tx, &owner, plant, "permissions").await?;
    let target_role = active_staff_role(&state.db, plant, staff).await?;
    let allowed = role_modules(&target_role);
    if request.permissions.len() != allowed.len() {
        return Err(AppError::BadRequest(
            "Submit each role module exactly once".into(),
        ));
    }
    let mut seen = std::collections::HashSet::new();
    for edit in &request.permissions {
        let ceiling = allowed
            .iter()
            .find(|(key, _, _)| *key == edit.key)
            .map(|(_, _, limit)| *limit)
            .ok_or_else(|| AppError::BadRequest("Module is outside this role ceiling".into()))?;
        let grant = edit.grant();
        if !matches!(owner.role.as_str(), "owner" | "plant_owner") {
            let limits:serde_json::Value=sqlx::query_scalar("SELECT permission_limits FROM plant_staff_manager_delegations WHERE plant_id=$1 AND user_id=$2 AND revoked_at IS NULL")
                .bind(plant).bind(owner.user_id).fetch_one(&mut *tx).await?;
            let limit = limits
                .get(&edit.key)
                .cloned()
                .and_then(|v| serde_json::from_value::<Grant>(v).ok())
                .unwrap_or(Grant::new(false, false, false));
            if !grant.within(limit) {
                return Err(AppError::Forbidden(
                    "Grant exceeds Owner-approved manager limits".into(),
                ));
            }
        }
        if !seen.insert(edit.key.as_str()) || !grant.within(ceiling) {
            return Err(AppError::BadRequest(
                "Duplicate or excessive module grant".into(),
            ));
        }
    }
    // Lock assignment so suspension cannot race with privilege writes.
    let current_role: Option<String> = sqlx::query_scalar(
        "SELECT ps.role FROM plant_staff ps JOIN users u ON u.id=ps.user_id \
         JOIN rmc_plants p ON p.id=ps.plant_id \
         WHERE ps.plant_id=$1 AND ps.user_id=$2 AND ps.is_active=TRUE \
         AND u.is_active=TRUE AND p.is_active=TRUE AND u.role=ps.role FOR UPDATE OF ps",
    )
    .bind(plant)
    .bind(staff)
    .fetch_optional(&mut *tx)
    .await?;
    if current_role.as_deref() != Some(target_role.as_str()) {
        return Err(AppError::Forbidden(
            "Inactive or changed staff assignment".into(),
        ));
    }
    for edit in &request.permissions {
        let old: Option<(bool, bool, bool, bool, bool)> = sqlx::query_as(
            "SELECT can_view,can_edit,can_approve,can_create,can_export FROM plant_staff_module_permissions \
             WHERE plant_id=$1 AND user_id=$2 AND module_key=$3 FOR UPDATE",
        )
        .bind(plant)
        .bind(staff)
        .bind(&edit.key)
        .fetch_optional(&mut *tx)
        .await?;
        let next = edit.grant();
        if old.map(|(v, e, a, c, x)| Grant {
            view: v,
            edit: e,
            approve: a,
            create: c,
            export: x,
        }) == Some(next)
        {
            continue;
        }
        sqlx::query(
            "INSERT INTO plant_staff_module_permissions \
             (plant_id,user_id,module_key,can_view,can_edit,can_approve,updated_by,can_create,can_export) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9) ON CONFLICT (plant_id,user_id,module_key) \
             DO UPDATE SET can_view=EXCLUDED.can_view,can_edit=EXCLUDED.can_edit, \
             can_approve=EXCLUDED.can_approve,can_create=EXCLUDED.can_create,can_export=EXCLUDED.can_export,updated_by=EXCLUDED.updated_by,updated_at=NOW()",
        )
        .bind(plant)
        .bind(staff)
        .bind(&edit.key)
        .bind(edit.view)
        .bind(edit.edit)
        .bind(edit.approve)
        .bind(owner.user_id)
        .bind(next.create).bind(next.export)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO plant_staff_module_permission_audit \
             (plant_id,staff_user_id,actor_user_id,module_key,old_grant,new_grant) \
             VALUES ($1,$2,$3,$4,$5,$6)",
        )
        .bind(plant)
        .bind(staff)
        .bind(owner.user_id)
        .bind(&edit.key)
        .bind(old.map(|(v, e, a, c, x)| {
            sqlx::types::Json(json!({"view":v,"edit":e,"approve":a,"create":c,"export":x}))
        }))
        .bind(sqlx::types::Json(json!(next)))
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(Json(
        json!({"plant_id":plant,"staff_user_id":staff,"role":target_role,"permissions":resolved(&state.db,plant,staff).await?}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dispatcher_configuration_has_no_finance_or_approval_grants() {
        assert_eq!(KEYS.len(), 6);
        assert_eq!(
            dispatcher_ceiling("dispatch_queue"),
            Some(Grant::new(true, true, false))
        );
        assert_eq!(
            dispatcher_ceiling("fleet_availability"),
            Some(Grant::new(true, true, false))
        );
        assert_eq!(
            dispatcher_ceiling("challan_gate_pass"),
            Some(Grant::new(true, true, false))
        );
        assert_eq!(
            dispatcher_ceiling("material_inventory"),
            Some(Grant::new(true, false, false))
        );
        for key in ["billing_ledger", "payroll"] {
            assert_eq!(
                dispatcher_ceiling(key),
                Some(Grant::new(false, false, false))
            );
        }
    }
    #[test]
    fn all_roles_have_bounded_scope_and_view_only_separation() {
        assert_eq!(STAFF_ROLES.len(), 8);
        for role in STAFF_ROLES {
            assert!(!role_modules(role).is_empty());
            assert!(role_modules(role)
                .iter()
                .all(|(key, _, grant)| { grant.within(role_ceiling(role, key).unwrap()) }));
            assert!(role_modules(role)
                .iter()
                .all(|(_, _, grant)| !grant.approve));
        }
        assert_eq!(
            role_ceiling("operator", "mix_designs"),
            Some(Grant::new(true, false, false))
        );
        assert_eq!(
            role_ceiling("supervisor", "payroll"),
            Some(Grant::new(false, false, false))
        );
        assert_eq!(
            role_ceiling("accountant", "billing_ledger"),
            Some(Grant::new(true, true, false))
        );
        assert_eq!(
            role_ceiling("quality_engineer", "mix_designs"),
            Some(Grant::new(true, true, false))
        );
        assert_eq!(
            role_ceiling("fleet_manager", "fleet_availability"),
            Some(Grant::new(true, true, false))
        );
        assert_eq!(
            role_ceiling("store_manager", "material_inventory"),
            Some(Grant::new(true, true, false))
        );
        for role in ["driver", "customer", "owner", "central_admin"] {
            assert!(role_modules(role).is_empty());
            assert!(role_ceiling(role, "payroll").is_none());
        }
    }
    #[test]
    fn escalation_and_inconsistent_grants_fail_closed() {
        let ceiling = dispatcher_ceiling("material_inventory").unwrap();
        assert!(!Grant::new(true, true, false).within(ceiling));
        assert!(!Grant::new(false, true, false).valid());
        assert!(!Grant::new(true, false, true).within(ceiling));
        assert!(!Grant::new(true, false, false).within(dispatcher_ceiling("payroll").unwrap()));
        assert_eq!(
            Grant::new(true, true, true).intersect(ceiling),
            Grant::new(true, false, false)
        );
        assert!(dispatcher_ceiling("unknown").is_none());
    }

    async fn quality_allowed(db: &PgPool, actor: &AuthUser, plant: Uuid, action: Action) -> bool {
        let mut connection = db.acquire().await.unwrap();
        require_staff_permission(&mut connection, actor, plant, "quality_register", action)
            .await
            .is_ok()
    }

    #[sqlx::test]
    async fn quality_grants_revoke_read_and_write_without_cross_plant_access(db: PgPool) {
        let owner: Uuid = sqlx::query_scalar(
            "INSERT INTO users(phone,hashed_password,full_name,role)
             VALUES($1,'unused','Quality Test Owner','owner') RETURNING id",
        )
        .bind(Uuid::new_v4().simple().to_string()[..18].to_string())
        .fetch_one(&db)
        .await
        .unwrap();
        let engineer: Uuid = sqlx::query_scalar(
            "INSERT INTO users(phone,hashed_password,full_name,role)
             VALUES($1,'unused','Quality Test Engineer','quality_engineer') RETURNING id",
        )
        .bind(Uuid::new_v4().simple().to_string()[..18].to_string())
        .fetch_one(&db)
        .await
        .unwrap();
        let plant: Uuid = sqlx::query_scalar(
            "INSERT INTO rmc_plants(owner_id,name,code,latitude,longitude,address_line,city,state,pincode,contact_phone)
             VALUES($1,'Quality Test Plant',$2,0,0,'Test','Test','Test','0','0') RETURNING id",
        )
        .bind(owner)
        .bind(format!("QUAL{}", &Uuid::new_v4().simple().to_string()[..8]))
        .fetch_one(&db)
        .await
        .unwrap();
        let another_plant: Uuid = sqlx::query_scalar(
            "INSERT INTO rmc_plants(owner_id,name,code,latitude,longitude,address_line,city,state,pincode,contact_phone)
             VALUES($1,'Other Test Plant',$2,0,0,'Test','Test','Test','0','0') RETURNING id",
        )
        .bind(owner)
        .bind(format!("QUAL{}", &Uuid::new_v4().simple().to_string()[..8]))
        .fetch_one(&db)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO plant_staff(plant_id,user_id,role,is_active)
             VALUES($1,$2,'quality_engineer',TRUE)",
        )
        .bind(plant)
        .bind(engineer)
        .execute(&db)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO plant_staff_module_permissions
             (plant_id,user_id,module_key,can_view,can_edit,can_approve,can_create,can_export,updated_by)
             VALUES($1,$2,'quality_register',TRUE,TRUE,FALSE,TRUE,FALSE,$3)
             ON CONFLICT (plant_id,user_id,module_key) DO UPDATE SET
             can_view=TRUE,can_edit=TRUE,can_create=TRUE",
        )
        .bind(plant)
        .bind(engineer)
        .bind(owner)
        .execute(&db)
        .await
        .unwrap();

        let actor = AuthUser {
            user_id: engineer,
            role: "quality_engineer".into(),
            phone: String::new(),
            email: None,
        };
        assert!(quality_allowed(&db, &actor, plant, Action::View).await);
        assert!(quality_allowed(&db, &actor, plant, Action::Create).await);
        assert!(!quality_allowed(&db, &actor, another_plant, Action::View).await);

        sqlx::query(
            "UPDATE plant_staff_module_permissions SET can_create=FALSE,can_edit=FALSE
             WHERE plant_id=$1 AND user_id=$2 AND module_key='quality_register'",
        )
        .bind(plant)
        .bind(engineer)
        .execute(&db)
        .await
        .unwrap();
        assert!(!quality_allowed(&db, &actor, plant, Action::Create).await);
        assert!(quality_allowed(&db, &actor, plant, Action::View).await);

        sqlx::query(
            "UPDATE plant_staff_module_permissions SET can_view=FALSE
             WHERE plant_id=$1 AND user_id=$2 AND module_key='quality_register'",
        )
        .bind(plant)
        .bind(engineer)
        .execute(&db)
        .await
        .unwrap();
        assert!(!quality_allowed(&db, &actor, plant, Action::View).await);

        sqlx::query("UPDATE plant_staff SET is_active=FALSE WHERE plant_id=$1 AND user_id=$2")
            .bind(plant)
            .bind(engineer)
            .execute(&db)
            .await
            .unwrap();
        assert!(!quality_allowed(&db, &actor, plant, Action::View).await);
    }
}
