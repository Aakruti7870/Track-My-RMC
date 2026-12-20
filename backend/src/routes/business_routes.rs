use crate::{
    auth::{middleware::check_role, AuthUser},
    error::AppError,
    state::AppState,
};
use axum::{
    extract::{Path, State},
    response::IntoResponse,
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::Row;
use uuid::Uuid;

pub(crate) async fn ensure_plant_staff_or_owner(
    state: &AppState,
    auth_user: &AuthUser,
    plant_id: Uuid,
) -> Result<(), AppError> {
    if auth_user.role == "owner" || auth_user.role == "plant_owner" {
        let is_owner: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM rmc_plants WHERE id = $1 AND owner_id = $2)",
        )
        .bind(plant_id)
        .bind(auth_user.user_id)
        .fetch_one(&state.db)
        .await?;
        if is_owner {
            return Ok(());
        }
    }
    let is_staff: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM plant_staff WHERE plant_id = $1 AND user_id = $2 AND is_active = TRUE AND removed_at IS NULL AND employment_status = 'ACTIVE')",
    )
    .bind(plant_id)
    .bind(auth_user.user_id)
    .fetch_one(&state.db)
    .await?;
    if !is_staff {
        return Err(AppError::Forbidden(
            "You are not authorized for this plant".to_string(),
        ));
    }
    Ok(())
}

#[derive(Debug, Deserialize, Serialize)]
pub struct CreateMaterialPayload {
    pub name: String,
    pub material_type: String,
    pub unit: Option<String>,
    pub current_stock: Option<f64>,
    pub minimum_stock: Option<f64>,
}

pub async fn list_materials(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path(plant_id): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    ensure_plant_staff_or_owner(&state, &auth_user, plant_id).await?;
    super::staff_module_permissions::require(
        &state,
        &auth_user,
        plant_id,
        "material_inventory",
        super::staff_module_permissions::Action::View,
    )
    .await?;

    let rows = sqlx::query(
        "SELECT id, name, material_type, unit, current_stock, minimum_stock FROM plant_materials WHERE plant_id = $1 ORDER BY name",
    )
    .bind(plant_id)
    .fetch_all(&state.db)
    .await?;

    let materials: Vec<_> = rows
        .into_iter()
        .map(|r| {
            let id: Uuid = r.get("id");
            let name: String = r.get("name");
            let material_type: String = r.get("material_type");
            let unit: String = r.get("unit");
            let current_stock: bigdecimal::BigDecimal = r.get("current_stock");
            let minimum_stock: bigdecimal::BigDecimal = r.get("minimum_stock");
            json!({
                "id": id,
                "name": name,
                "material_type": material_type,
                "unit": unit,
                "current_stock": current_stock,
                "minimum_stock": minimum_stock
            })
        })
        .collect();

    Ok(Json(json!({ "success": true, "materials": materials })))
}

pub async fn create_material(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path(plant_id): Path<Uuid>,
    Json(payload): Json<CreateMaterialPayload>,
) -> Result<impl IntoResponse, AppError> {
    check_role(
        &auth_user,
        &[
            "owner",
            "plant_owner",
            "admin",
            "store_manager",
            "supervisor",
        ],
    )?;
    ensure_plant_staff_or_owner(&state, &auth_user, plant_id).await?;
    super::staff_module_permissions::require(
        &state,
        &auth_user,
        plant_id,
        "material_inventory",
        super::staff_module_permissions::Action::Create,
    )
    .await?;

    let unit = payload.unit.unwrap_or_else(|| "kg".to_string());
    let current = payload.current_stock.unwrap_or(0.0);
    let minimum = payload.minimum_stock.unwrap_or(0.0);

    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO plant_materials (plant_id, name, material_type, unit, current_stock, minimum_stock)
        VALUES ($1, $2, $3, $4, $5::numeric, $6::numeric)
        RETURNING id
        "#,
    )
    .bind(plant_id)
    .bind(&payload.name)
    .bind(&payload.material_type)
    .bind(&unit)
    .bind(current)
    .bind(minimum)
    .fetch_one(&state.db)
    .await?;

    Ok(Json(
        json!({ "success": true, "id": id, "message": "Material created" }),
    ))
}

#[derive(Debug, Deserialize, Serialize)]
pub struct AdjustMaterialPayload {
    #[serde(alias = "delta")]
    pub quantity_change: f64,
    #[serde(alias = "note")]
    pub reason: String,
}

pub async fn adjust_material_stock(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path((plant_id, material_id)): Path<(Uuid, Uuid)>,
    Json(payload): Json<AdjustMaterialPayload>,
) -> Result<impl IntoResponse, AppError> {
    if !payload.quantity_change.is_finite()
        || payload.quantity_change == 0.0
        || !(10..=500).contains(&payload.reason.trim().len())
    {
        return Err(AppError::BadRequest(
            "Provide a finite stock adjustment and a reason of 10 to 500 characters".into(),
        ));
    }
    if payload.quantity_change < 0.0 && !matches!(auth_user.role.as_str(), "owner" | "plant_owner")
    {
        return Err(AppError::Forbidden(
            "Plant Owner approval is required for manual stock reductions".into(),
        ));
    }
    check_role(
        &auth_user,
        &[
            "owner",
            "plant_owner",
            "admin",
            "store_manager",
            "supervisor",
        ],
    )?;
    ensure_plant_staff_or_owner(&state, &auth_user, plant_id).await?;
    super::staff_module_permissions::require(
        &state,
        &auth_user,
        plant_id,
        "material_inventory",
        super::staff_module_permissions::Action::Edit,
    )
    .await?;

    let mut tx = state.db.begin().await?;

    let changed = sqlx::query(
        r#"
        UPDATE plant_materials
        SET current_stock = current_stock + $1::numeric, updated_at = NOW()
        WHERE id = $2 AND plant_id = $3 AND current_stock + $1::numeric >= 0
        "#,
    )
    .bind(payload.quantity_change)
    .bind(material_id)
    .bind(plant_id)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if changed != 1 {
        return Err(AppError::Conflict(
            "Material is outside this plant or stock would become negative".into(),
        ));
    }

    sqlx::query(
        r#"
        INSERT INTO plant_material_adjustments (material_id, adjusted_by, quantity_change, reason)
        VALUES ($1, $2, $3::numeric, $4)
        "#,
    )
    .bind(material_id)
    .bind(auth_user.user_id)
    .bind(payload.quantity_change)
    .bind(&payload.reason)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;

    Ok(Json(
        json!({ "success": true, "message": "Stock adjusted successfully" }),
    ))
}

#[derive(Debug, Deserialize, Serialize)]
pub struct CreateVehiclePayload {
    pub registration_number: String,
    pub capacity_m3: Option<f64>,
    pub driver_id: Option<Uuid>,
}

pub(crate) async fn require_fleet_access(
    state: &AppState,
    user: &AuthUser,
    plant: Uuid,
    action: super::staff_module_permissions::Action,
) -> Result<(), AppError> {
    if super::plant_staff_manager::require_capability(state, user, plant, "fleet")
        .await
        .is_ok()
    {
        return Ok(());
    }
    super::staff_module_permissions::require(state, user, plant, "fleet_availability", action).await
}

pub async fn list_vehicles(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path(plant_id): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    ensure_plant_staff_or_owner(&state, &auth_user, plant_id).await?;
    require_fleet_access(
        &state,
        &auth_user,
        plant_id,
        super::staff_module_permissions::Action::View,
    )
    .await?;

    let rows = sqlx::query(
        r#"
        SELECT m.id, m.registration_number, m.capacity_m3, m.status, m.driver_id,
               u.full_name as driver_name, u.phone as driver_phone
        FROM transit_mixers m
        LEFT JOIN users u ON u.id = m.driver_id
        WHERE m.plant_id = $1
        ORDER BY m.registration_number
        "#,
    )
    .bind(plant_id)
    .fetch_all(&state.db)
    .await?;

    let vehicles: Vec<_> = rows
        .into_iter()
        .map(|r| {
            let id: Uuid = r.get("id");
            let registration_number: String = r.get("registration_number");
            let capacity_m3: bigdecimal::BigDecimal = r.get("capacity_m3");
            let status: String = r.get("status");
            let driver_id: Option<Uuid> = r.get("driver_id");
            let driver_name: Option<String> = r.get("driver_name");
            let driver_phone: Option<String> = r.get("driver_phone");
            json!({
                "id": id,
                "registration_number": registration_number,
                "capacity_m3": capacity_m3,
                "status": status,
                "driver_id": driver_id,
                "driver_name": driver_name,
                "driver_phone": driver_phone
            })
        })
        .collect();

    Ok(Json(json!({ "success": true, "vehicles": vehicles })))
}

pub async fn create_vehicle(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path(plant_id): Path<Uuid>,
    Json(payload): Json<CreateVehiclePayload>,
) -> Result<impl IntoResponse, AppError> {
    if auth_user.role == "fleet_manager" {
        super::staff_module_permissions::require(
            &state,
            &auth_user,
            plant_id,
            "fleet_availability",
            super::staff_module_permissions::Action::Create,
        )
        .await?;
    } else {
        super::plant_staff_manager::require_capability(&state, &auth_user, plant_id, "fleet")
            .await?;
    }
    let cap = payload.capacity_m3.unwrap_or(6.0);
    if !cap.is_finite()
        || !(0.5..=20.0).contains(&cap)
        || payload.registration_number.trim().is_empty()
        || payload.registration_number.len() > 30
    {
        return Err(AppError::BadRequest(
            "Enter a valid TM registration and capacity".into(),
        ));
    }
    let mut tx = state.db.begin().await?;
    if auth_user.role != "fleet_manager" {
        super::plant_staff_manager::lock_authorization(&mut tx, &auth_user, plant_id, "fleet")
            .await?;
    }
    if let Some(driver) = payload.driver_id {
        if auth_user.role == "fleet_manager" {
            super::staff_module_permissions::require(
                &state,
                &auth_user,
                plant_id,
                "driver_roster",
                super::staff_module_permissions::Action::Edit,
            )
            .await?;
        } else {
            super::plant_staff_manager::lock_authorization(
                &mut tx, &auth_user, plant_id, "drivers",
            )
            .await?;
        }
        let verified:Option<Uuid>=sqlx::query_scalar("SELECT u.id FROM users u JOIN driver_employment_profiles d ON d.driver_id=u.id WHERE u.id=$1 AND u.role='driver' AND u.is_active AND u.is_verified AND d.plant_id=$2 AND d.is_active FOR SHARE OF u,d")
            .bind(driver).bind(plant_id).fetch_optional(&mut *tx).await?;
        if verified.is_none() {
            return Err(AppError::Forbidden(
                "Driver must be verified and active in this plant".into(),
            ));
        }
    }
    let id:Uuid=sqlx::query_scalar("INSERT INTO transit_mixers(plant_id,registration_number,capacity_m3,driver_id,status) VALUES($1,$2,$3::numeric,$4,'idle') RETURNING id")
        .bind(plant_id).bind(payload.registration_number.trim()).bind(cap).bind(payload.driver_id).fetch_one(&mut *tx).await?;
    sqlx::query("INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata) VALUES($1,'fleet.vehicle.create','transit_mixer',$2,$3)")
        .bind(auth_user.user_id).bind(id).bind(json!({"plant_id":plant_id,"driver_id":payload.driver_id,"actor_role":auth_user.role})).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(
        json!({"success":true,"id":id,"message":"Vehicle added"}),
    ))
}

#[derive(Debug, Deserialize, Serialize)]
pub struct UpdateVehicleStatusPayload {
    pub status: String,
}

pub async fn update_vehicle_status(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path((plant_id, vehicle_id)): Path<(Uuid, Uuid)>,
    Json(payload): Json<UpdateVehicleStatusPayload>,
) -> Result<impl IntoResponse, AppError> {
    if !["idle", "available", "maintenance", "inactive"].contains(&payload.status.as_str()) {
        return Err(AppError::BadRequest(
            "Unsupported mixer availability status".into(),
        ));
    }
    ensure_plant_staff_or_owner(&state, &auth_user, plant_id).await?;
    require_fleet_access(
        &state,
        &auth_user,
        plant_id,
        super::staff_module_permissions::Action::Edit,
    )
    .await?;

    let mut tx = state.db.begin().await?;
    let updated =
        sqlx::query("UPDATE transit_mixers SET status = $1 WHERE id = $2 AND plant_id = $3")
            .bind(&payload.status)
            .bind(vehicle_id)
            .bind(plant_id)
            .execute(&mut *tx)
            .await?
            .rows_affected();
    if updated != 1 {
        return Err(AppError::NotFound("Vehicle not found in this plant".into()));
    }
    sqlx::query("INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata) VALUES($1,'fleet.vehicle.status','transit_mixer',$2,$3)")
        .bind(auth_user.user_id)
        .bind(vehicle_id.to_string())
        .bind(json!({"plant_id":plant_id,"status":payload.status,"actor_role":auth_user.role}))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    Ok(Json(
        json!({ "success": true, "message": "Vehicle status updated" }),
    ))
}

#[derive(Debug, Deserialize, Serialize)]
pub struct AddStaffPayload {
    pub user_id: Uuid,
    pub role: String,
}

pub async fn add_plant_staff(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path(plant_id): Path<Uuid>,
    Json(payload): Json<AddStaffPayload>,
) -> Result<impl IntoResponse, AppError> {
    super::plant_staff_manager::require_manager_or_owner(&state, &auth_user, plant_id).await?;

    if auth_user.user_id == payload.user_id {
        return Err(AppError::Forbidden(
            "Self-assignment is not permitted".into(),
        ));
    }
    // Staff linking only: never create users, grant a different global role, or
    // enrol drivers in the email-OTP plant_staff system.
    let allowed = [
        "dispatcher",
        "operator",
        "supervisor",
        "accountant",
        "quality_engineer",
        "fleet_manager",
        "store_manager",
    ];
    if !allowed.contains(&payload.role.as_str()) {
        return Err(AppError::BadRequest(
            "Select an existing non-privileged plant staff role".into(),
        ));
    }
    let mut tx = state.db.begin().await?;
    let stored_role: Option<String> =
        sqlx::query_scalar("SELECT role FROM users WHERE id=$1 AND is_active=TRUE AND email IS NOT NULL AND btrim(email)<>'' AND work_email_verified_at IS NOT NULL FOR UPDATE")
            .bind(payload.user_id)
            .fetch_optional(&mut *tx)
            .await?;
    if stored_role.as_deref() != Some(payload.role.as_str()) {
        return Err(AppError::Conflict(
            "The selected existing user must already have the chosen staff role".into(),
        ));
    }

    // Do not bind an already assigned employee to a second plant.
    let other_plant: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM plant_staff
         WHERE user_id=$1 AND removed_at IS NULL)",
    )
    .bind(payload.user_id)
    .fetch_one(&mut *tx)
    .await?;
    if other_plant {
        return Err(AppError::Conflict(
            "Employee already belongs to another active plant".into(),
        ));
    }
    super::plant_staff_manager::lock_authorization(&mut tx, &auth_user, plant_id, "staff").await?;
    sqlx::query(
        "INSERT INTO plant_staff(plant_id,user_id,role,is_active,removed_at,removed_by)
         VALUES ($1,$2,$3,TRUE,NULL,NULL)
         ON CONFLICT(plant_id,user_id) DO UPDATE SET role=EXCLUDED.role,
             is_active=TRUE,removed_at=NULL,removed_by=NULL,employment_status='ACTIVE',assignment_id=uuid_generate_v4()",
    )
    .bind(plant_id)
    .bind(payload.user_id)
    .bind(&payload.role)
    .execute(&mut *tx)
    .await
    .map_err(|err| {
        if err.as_database_error().and_then(|db| db.constraint())
            == Some("ux_plant_staff_reserved_role")
        {
            AppError::Conflict("Job role occupied. Remove the previous assignment first.".into())
        } else {
            AppError::DatabaseError(err)
        }
    })?;
    super::staff_lifecycle::revoke_in_tx(&mut tx, payload.user_id, auth_user.user_id).await?;
    sqlx::query("DELETE FROM plant_staff_module_permissions WHERE plant_id=$1 AND user_id=$2")
        .bind(plant_id)
        .bind(payload.user_id)
        .execute(&mut *tx)
        .await?;
    super::staff_lifecycle::audit(
        &mut tx,
        &auth_user,
        plant_id,
        payload.user_id,
        "ASSIGNED",
        None,
        "Verified work-email identity linked by legacy staff client",
    )
    .await?;
    sqlx::query(
        "INSERT INTO plant_staff_role_slot_audit(plant_id,staff_user_id,actor_user_id,role,action)
         VALUES($1,$2,$3,$4,'ASSIGNED')",
    )
    .bind(plant_id)
    .bind(payload.user_id)
    .bind(auth_user.user_id)
    .bind(&payload.role)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    Ok(Json(
        json!({ "success": true, "message": "Staff member assigned" }),
    ))
}

pub async fn suspend_plant_staff(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path((plant_id, user_id)): Path<(Uuid, Uuid)>,
) -> Result<impl IntoResponse, AppError> {
    super::staff_lifecycle::apply(
        &state,
        &auth_user,
        plant_id,
        user_id,
        "suspend",
        "Legacy staff-management client request",
    )
    .await?;
    Ok(Json(json!({"success":true})))
}

pub async fn activate_plant_staff(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path((plant_id, user_id)): Path<(Uuid, Uuid)>,
) -> Result<impl IntoResponse, AppError> {
    super::staff_lifecycle::apply(
        &state,
        &auth_user,
        plant_id,
        user_id,
        "reactivate",
        "Legacy staff-management client request",
    )
    .await?;
    Ok(Json(json!({"success":true})))
}

pub async fn remove_plant_staff(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path((plant_id, user_id)): Path<(Uuid, Uuid)>,
) -> Result<impl IntoResponse, AppError> {
    super::staff_lifecycle::apply(
        &state,
        &auth_user,
        plant_id,
        user_id,
        "remove",
        "Legacy staff-management client request",
    )
    .await?;
    Ok(Json(json!({"success":true})))
}

pub async fn list_plant_customers(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path(plant_id): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    ensure_plant_staff_or_owner(&state, &auth_user, plant_id).await?;
    super::staff_module_permissions::require(
        &state,
        &auth_user,
        plant_id,
        "quotations",
        super::staff_module_permissions::Action::View,
    )
    .await?;

    let customers = plant_customers(&state.db, plant_id).await?;
    Ok(Json(json!({ "success": true, "customers": customers })))
}

async fn plant_customers(
    db: &sqlx::PgPool,
    plant: Uuid,
) -> Result<Vec<serde_json::Value>, sqlx::Error> {
    // Only orders establish a relationship with a user. Never look up arbitrary accounts.
    // OTP accounts already store international digits, even when there are ten.
    sqlx::query_scalar(
        "WITH served AS (
            SELECT u.id, u.full_name, u.phone, u.email, COUNT(*) AS total_orders,
              '+' || ltrim(u.phone, '+') AS phone_e164
            FROM orders o JOIN users u ON u.id=o.customer_id
            WHERE o.plant_id=$1 GROUP BY u.id
         )
         SELECT jsonb_build_object('id',COALESCE(s.id,c.id),'name',COALESCE(s.full_name,c.name),
           'phone',COALESCE(s.phone,c.phone_e164),'email',s.email,
           'total_orders',COALESCE(s.total_orders,0),'invite_status',c.invite_status,'invite_phone',c.phone_e164)
         FROM served s FULL JOIN (SELECT * FROM plant_customer_contacts WHERE plant_id=$1) c
           ON c.phone_e164=s.phone_e164
         ORDER BY COALESCE(s.full_name,c.name)",
    )
    .bind(plant)
    .fetch_all(db)
    .await
}

#[derive(Deserialize)]
pub struct PlantCustomer {
    name: String,
    phone: String,
    #[serde(default)]
    whatsapp_consent: bool,
}

pub async fn add_plant_customer(
    State(state): State<AppState>,
    user: AuthUser,
    Path(plant): Path<Uuid>,
    Json(input): Json<PlantCustomer>,
) -> Result<impl IntoResponse, AppError> {
    ensure_plant_staff_or_owner(&state, &user, plant).await?;
    super::staff_module_permissions::require(
        &state,
        &user,
        plant,
        "quotations",
        super::staff_module_permissions::Action::Create,
    )
    .await?;
    let sender = state.config.crm_meta_phone_id().ok().flatten();
    let active = std::env::var("DISPATCH_WHATSAPP_MARKETING_ENABLED").as_deref() == Ok("true")
        && std::env::var("META_MARKETING_TEMPLATE_NAME").is_ok_and(|s| !s.trim().is_empty())
        && state
            .config
            .meta_whatsapp_token
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());
    let status = save_contact(
        &state.db,
        plant,
        user.user_id,
        input,
        sender.as_deref().filter(|_| active),
    )
    .await?;
    Ok(Json(json!({"success":true,"invite_status":status})))
}

async fn save_contact(
    db: &sqlx::PgPool,
    plant: Uuid,
    actor: Uuid,
    input: PlantCustomer,
    sender: Option<&str>,
) -> Result<String, AppError> {
    let name = input.name.trim();
    if name.is_empty() || name.chars().count() > 120 || name.chars().any(char::is_control) {
        return Err(AppError::BadRequest(
            "Enter a customer name of 1–120 characters".into(),
        ));
    }
    let digits =
        crate::security::phone::canonical_login_phone(input.phone.trim()).ok_or_else(|| {
            AppError::BadRequest("Enter 10 digits or a number with +country code".into())
        })?;
    let phone = format!("+{digits}");
    let status: Option<String> = sqlx::query_scalar(
        "INSERT INTO plant_customer_contacts
         (plant_id,name,phone_e164,created_by,consent_at,consent_by,sender_phone_id,invite_status)
         SELECT $1,$2,$3,$4,CASE WHEN $5 THEN now() END,CASE WHEN $5 THEN $4 END,$6,
           CASE WHEN NOT $5 THEN 'not_requested'
                WHEN $6::text IS NULL OR NOT EXISTS (
                  SELECT 1 FROM dispatch_whatsapp_plant_settings WHERE plant_id=$1 AND enabled AND marketing_enabled)
                  OR EXISTS (SELECT 1 FROM whatsapp_marketing_opt_outs WHERE phone_e164=$3)
                  THEN 'skipped' ELSE 'pending' END
         ON CONFLICT (plant_id,phone_e164) DO UPDATE SET
           consent_at=EXCLUDED.consent_at,consent_by=EXCLUDED.consent_by,
           sender_phone_id=EXCLUDED.sender_phone_id,invite_status=EXCLUDED.invite_status
         WHERE plant_customer_contacts.invite_status IN ('not_requested','skipped')
           AND EXCLUDED.invite_status='pending'
         RETURNING invite_status"
    )
    .bind(plant)
    .bind(name)
    .bind(phone)
    .bind(actor)
    .bind(input.whatsapp_consent)
    .bind(sender.filter(|s| input.whatsapp_consent && !s.is_empty()))
    .fetch_optional(db)
    .await?;
    status.ok_or_else(|| {
        AppError::Conflict("This mobile number is already saved for this plant".into())
    })
}

#[cfg(test)]
mod plant_customer_tests {
    use super::*;
    #[sqlx::test]
    async fn contact_consent_and_isolation(db: sqlx::PgPool) {
        let owner: Uuid = sqlx::query_scalar(
            "INSERT INTO users(phone,hashed_password,full_name,role)
          VALUES('fixture-owner','unused','Owner','owner') RETURNING id",
        )
        .fetch_one(&db)
        .await
        .unwrap();
        let plants:Vec<Uuid>=sqlx::query_scalar("INSERT INTO rmc_plants(owner_id,name,code,latitude,longitude,address_line,city,state,pincode,contact_phone)
         SELECT $1,'Test',code,19,73,'Test','Panvel','MH','410206','000' FROM (VALUES ('TEST1'),('TEST2')) p(code) RETURNING id")
         .bind(owner).fetch_all(&db).await.unwrap();
        let plant = plants[0];
        let contact = |phone: &str, whatsapp_consent| PlantCustomer {
            name: "Site buyer".into(),
            phone: phone.into(),
            whatsapp_consent,
        };
        assert!(
            save_contact(&db, plant, owner, contact("invalid", true), Some("123"))
                .await
                .is_err()
        );
        assert_eq!(
            save_contact(&db, plant, owner, contact("9000000001", false), Some("123"))
                .await
                .unwrap(),
            "not_requested"
        );
        assert!(plant_customers(&db, plants[1]).await.unwrap().is_empty());
        sqlx::query("INSERT INTO dispatch_whatsapp_plant_settings(plant_id,enabled,marketing_enabled) VALUES($1,true,true)").bind(plant).execute(&db).await.unwrap();
        assert_eq!(
            save_contact(
                &db,
                plant,
                owner,
                contact("+919000000001", true),
                Some("123")
            )
            .await
            .unwrap(),
            "pending"
        );
        assert!(matches!(
            save_contact(&db, plant, owner, contact("9000000001", true), Some("123")).await,
            Err(AppError::Conflict(_))
        ));
        let rows = plant_customers(&db, plant).await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["total_orders"], 0);
        assert_eq!(rows[0]["invite_status"], "pending");
        let customer: Uuid = sqlx::query_scalar(
            "INSERT INTO users(phone,hashed_password,full_name,role)
             VALUES('919000000001','unused','Buyer','customer') RETURNING id",
        )
        .fetch_one(&db)
        .await
        .unwrap();
        let site: Uuid = sqlx::query_scalar(
            "INSERT INTO customer_sites(customer_id,name,address_line,city,state,pincode,latitude,longitude,contact_person,contact_phone)
             VALUES($1,'Site','Address','Panvel','MH','410206',19,73,'Buyer','9000000001') RETURNING id"
        ).bind(customer).fetch_one(&db).await.unwrap();
        sqlx::query(
            "INSERT INTO orders(order_number,customer_id,plant_id,site_id,concrete_grade,total_quantity_m3,delivery_date,delivery_time_slot,total_amount)
             VALUES('CONTACT-TEST',$1,$2,$3,'M25',6,CURRENT_DATE,'10:00',100)"
        ).bind(customer).bind(plant).bind(site).execute(&db).await.unwrap();
        let rows = plant_customers(&db, plant).await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["total_orders"], 1);
        assert_eq!(rows[0]["id"], customer.to_string());
        assert_eq!(rows[0]["invite_status"], "pending");

        // The same ten digits can be an international account or a local Indian input.
        // Neither order history nor invitation status may cross between them.
        save_contact(&db, plant, owner, contact("+4523456789", true), Some("123"))
            .await
            .unwrap();
        save_contact(&db, plant, owner, contact("4523456789", false), Some("123"))
            .await
            .unwrap();
        let international: Uuid = sqlx::query_scalar(
            "INSERT INTO users(phone,hashed_password,full_name,role)
             VALUES('4523456789','unused','International buyer','customer') RETURNING id",
        )
        .fetch_one(&db)
        .await
        .unwrap();
        sqlx::query(
            "WITH site AS (
                INSERT INTO customer_sites(customer_id,name,address_line,city,state,pincode,latitude,longitude,contact_person,contact_phone)
                VALUES($1,'Site','Address','Panvel','MH','410206',19,73,'Buyer','4523456789') RETURNING id
             )
             INSERT INTO orders(order_number,customer_id,plant_id,site_id,concrete_grade,total_quantity_m3,delivery_date,delivery_time_slot,total_amount)
             SELECT 'CONTACT-INTL',$1,$2,id,'M25',6,CURRENT_DATE,'10:00',100 FROM site",
        )
        .bind(international)
        .bind(plant)
        .execute(&db)
        .await
        .unwrap();
        let rows = plant_customers(&db, plant).await.unwrap();
        assert_eq!(rows.len(), 3);
        let buyer = rows
            .iter()
            .find(|r| r["id"] == international.to_string())
            .unwrap();
        assert_eq!(buyer["invite_phone"], "+4523456789");
        assert_eq!(buyer["invite_status"], "pending");
        assert_eq!(buyer["total_orders"], 1);
        let separate = rows
            .iter()
            .find(|r| r["invite_phone"] == "+914523456789")
            .unwrap();
        assert_eq!(separate["total_orders"], 0);
        assert_eq!(separate["invite_status"], "not_requested");

        sqlx::query("INSERT INTO whatsapp_marketing_opt_outs(phone_e164,source) VALUES('+919000000002','whatsapp_stop')").execute(&db).await.unwrap();
        assert_eq!(
            save_contact(&db, plant, owner, contact("9000000002", true), Some("123"))
                .await
                .unwrap(),
            "skipped"
        );
    }
}
