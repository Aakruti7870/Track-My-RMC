//! Driver self-service identity and owner-managed onboarding; preserves trip/attendance routes.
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
use chrono::{NaiveDate, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;
use uuid::Uuid;

fn experience_label(months: Option<i32>) -> String {
    match months {
        None => "Not provided".into(),
        Some(value) => {
            let years = value / 12;
            let remaining = value % 12;
            let year_label = if years == 1 { "Year" } else { "Years" };
            let month_label = if remaining == 1 { "Month" } else { "Months" };
            match (years, remaining) {
                (0, months) => format!("{months} {month_label}"),
                (years, 0) => format!("{years} {year_label}"),
                (years, months) => format!("{years} {year_label} {months} {month_label}"),
            }
        }
    }
}

pub async fn get_driver_identity(
    State(state): State<AppState>,
    auth_user: AuthUser,
) -> Result<impl IntoResponse, AppError> {
    check_role(&auth_user, &["driver"])?;
    let name: String = sqlx::query_scalar(
        "SELECT full_name FROM users WHERE id=$1 AND role='driver' AND is_active=TRUE",
    )
    .bind(auth_user.user_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound("Active driver not found".into()))?;

    // Never guess between two simultaneous plant assignments.
    let plants = sqlx::query(
        r#"SELECT p.id, p.name, p.address_line FROM rmc_plants p
           WHERE p.is_active=TRUE AND (
               EXISTS (SELECT 1 FROM transit_mixers tm WHERE tm.plant_id=p.id AND tm.driver_id=$1)
               OR EXISTS (SELECT 1 FROM driver_employment_profiles ep
                          WHERE ep.plant_id=p.id AND ep.driver_id=$1 AND ep.is_active=TRUE)
           ) ORDER BY p.id LIMIT 2"#,
    )
    .bind(auth_user.user_id)
    .fetch_all(&state.db)
    .await?;
    if plants.len() > 1 {
        return Err(AppError::Conflict(
            "Multiple plant assignments detected. Contact your plant owner.".into(),
        ));
    }
    let Some(plant) = plants.first() else {
        return Ok(Json(json!({
            "success": true, "plant_name": null, "plant_address": null,
            "tm_number": null, "driver_name": name, "blood_group": null,
            "driving_licence_number": null, "driving_licence_valid_until": null,
            "emergency_contact_1": null, "emergency_contact_2": null,
            "employment": {
                "employee_id": null, "company_joining_date": null,
                "total_driving_experience_months": null,
                "total_driving_experience_display": "Not provided"
            }
        })));
    };
    let plant_id: Uuid = plant.get("id");
    let tm: Option<String> = sqlx::query_scalar(
        "SELECT registration_number FROM transit_mixers WHERE plant_id=$1 AND driver_id=$2 ORDER BY created_at DESC LIMIT 1",
    ).bind(plant_id).bind(auth_user.user_id).fetch_optional(&state.db).await?;

    let profile = sqlx::query(
        r#"SELECT employee_code, company_joining_date, total_driving_experience_months,
                  blood_group, emergency_contact_1_name, emergency_contact_1_phone,
                  emergency_contact_2_name, emergency_contact_2_phone,
                  driving_licence_number, driving_licence_valid_until
           FROM driver_employment_profiles
           WHERE plant_id=$1 AND driver_id=$2 AND is_active=TRUE"#,
    )
    .bind(plant_id)
    .bind(auth_user.user_id)
    .fetch_optional(&state.db)
    .await?;

    let field = |key: &str| -> Option<String> {
        profile
            .as_ref()
            .and_then(|p| p.get::<Option<String>, _>(key))
    };
    let date = profile
        .as_ref()
        .and_then(|p| p.get::<Option<NaiveDate>, _>("company_joining_date"));
    let months = profile
        .as_ref()
        .and_then(|p| p.get::<Option<i32>, _>("total_driving_experience_months"));
    let licence_valid_until = profile
        .as_ref()
        .and_then(|p| p.get::<Option<NaiveDate>, _>("driving_licence_valid_until"));
    Ok(Json(json!({
        "success": true,
        "plant_name": plant.get::<String, _>("name"),
        "plant_address": plant.get::<String, _>("address_line"),
        "tm_number": tm,
        "driver_name": name,
        "blood_group": field("blood_group"),
        "driving_licence_number": field("driving_licence_number"),
        "driving_licence_valid_until": licence_valid_until.map(|date| date.to_string()),
        "emergency_contact_1": {
            "name": field("emergency_contact_1_name"),
            "phone": field("emergency_contact_1_phone")
        },
        "emergency_contact_2": {
            "name": field("emergency_contact_2_name"),
            "phone": field("emergency_contact_2_phone")
        },
        "employment": {
            "employee_id": field("employee_code"),
            "company_joining_date": date.map(|d| d.to_string()),
            "total_driving_experience_months": months,
            "total_driving_experience_display": experience_label(months)
        }
    })))
}

async fn require_driver_management(
    state: &AppState,
    user: &AuthUser,
    plant: Uuid,
    action: super::staff_module_permissions::Action,
) -> Result<(), AppError> {
    // PII and emergency contacts are restricted to explicitly authorized plant identities.
    if matches!(user.role.as_str(), "owner" | "plant_owner") {
        return super::plant_staff_manager::require_owner(state, user, plant).await;
    }
    if user.role == "fleet_manager" {
        super::business_routes::ensure_plant_staff_or_owner(state, user, plant).await?;
        return super::staff_module_permissions::require(
            state,
            user,
            plant,
            "driver_roster",
            action,
        )
        .await;
    }
    super::plant_staff_manager::require_capability(state, user, plant, "drivers").await
}

pub async fn list_plant_drivers(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path(plant_id): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    require_driver_management(
        &state,
        &auth_user,
        plant_id,
        super::staff_module_permissions::Action::View,
    )
    .await?;
    let drivers: Vec<Value> = sqlx::query_scalar(
        r#"SELECT jsonb_build_object(
            'driver_id', d.id, 'driver_name', d.full_name, 'phone', d.phone, 'verified',d.is_verified,
            'employee_id', ep.employee_code, 'company_joining_date', ep.company_joining_date,
            'total_driving_experience_months', ep.total_driving_experience_months,
            'blood_group', ep.blood_group,
            'driving_licence_number', ep.driving_licence_number,
            'driving_licence_valid_until', ep.driving_licence_valid_until,
            'emergency_contact_1_name', ep.emergency_contact_1_name,
            'emergency_contact_1_phone', ep.emergency_contact_1_phone,
            'emergency_contact_2_name', ep.emergency_contact_2_name,
            'emergency_contact_2_phone', ep.emergency_contact_2_phone,
            'is_active', ep.is_active,'employment_status',ep.employment_status,'released_at',ep.released_at,
            'tm_number', (SELECT tm.registration_number FROM transit_mixers tm
                          WHERE tm.plant_id=ep.plant_id AND tm.driver_id=d.id
                          ORDER BY tm.created_at DESC LIMIT 1)
        ) FROM driver_employment_profiles ep
        JOIN users d ON d.id=ep.driver_id AND d.role='driver'
        WHERE ep.plant_id=$1 ORDER BY d.full_name LIMIT 500"#,
    )
    .bind(plant_id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(json!({"success": true, "drivers": drivers})))
}

#[derive(Debug, Deserialize)]
pub struct UpsertDriverProfile {
    pub phone: String,
    pub employee_id: String,
    pub company_joining_date: String,
    pub total_driving_experience_months: i32,
    pub blood_group: Option<String>,
    pub driving_licence_number: Option<String>,
    pub driving_licence_valid_until: Option<String>,
    // Older app versions omit this flag. Their profile saves must not erase
    // licence data recorded by a newer owner-managed client.
    #[serde(default)]
    pub update_driving_licence: bool,
    pub emergency_contact_1_name: Option<String>,
    pub emergency_contact_1_phone: Option<String>,
    pub emergency_contact_2_name: Option<String>,
    pub emergency_contact_2_phone: Option<String>,
    pub transit_mixer_id: Option<Uuid>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DriverInvitation {
    pub phone: String,
    pub name: String,
    pub reason: String,
}
pub async fn invite_driver(
    State(state): State<AppState>,
    actor: AuthUser,
    Path(plant): Path<Uuid>,
    Json(body): Json<DriverInvitation>,
) -> Result<Json<Value>, AppError> {
    require_driver_management(
        &state,
        &actor,
        plant,
        super::staff_module_permissions::Action::Create,
    )
    .await?;
    register_driver(&state, plant, body, DriverInviteActor::Plant(&actor)).await
}

enum DriverInviteActor<'a> {
    Plant(&'a AuthUser),
    Central(&'a WebAdmin, &'a HeaderMap),
}

pub async fn admin_invite_driver(
    State(state): State<AppState>,
    admin: WebAdmin,
    headers: HeaderMap,
    Path(plant): Path<Uuid>,
    Json(body): Json<DriverInvitation>,
) -> Result<Json<Value>, AppError> {
    admin.require("plant.view")?;
    admin.require("user.view")?;
    admin.require("plant_owners.manage")?;
    super::control_center_routes::require_recent_step_up(&state, &admin, &headers).await?;
    register_driver(
        &state,
        plant,
        body,
        DriverInviteActor::Central(&admin, &headers),
    )
    .await
}

async fn register_driver(
    state: &AppState,
    plant: Uuid,
    body: DriverInvitation,
    actor: DriverInviteActor<'_>,
) -> Result<Json<Value>, AppError> {
    let (actor_id, actor_role) = match &actor {
        DriverInviteActor::Plant(actor) => (actor.user_id, actor.role.as_str()),
        DriverInviteActor::Central(admin, _) => (admin.user_id, admin.role.as_str()),
    };
    let phone = crate::security::phone::canonical_login_phone(&body.phone).ok_or_else(|| {
        AppError::BadRequest("Enter a valid driver phone with country code".into())
    })?;
    if body.name.trim().is_empty()
        || body.name.len() > 120
        || !(10..=500).contains(&body.reason.trim().len())
    {
        return Err(AppError::BadRequest(
            "Provide a driver name and onboarding reason".into(),
        ));
    }
    let mut tx = state.db.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 1))")
        .bind(&phone)
        .execute(&mut *tx)
        .await?;
    let existing: Option<(Uuid, String, bool)> =
        sqlx::query_as("SELECT id,role,is_active FROM users WHERE phone=$1 FOR UPDATE")
            .bind(&phone)
            .fetch_optional(&mut *tx)
            .await?;
    let driver=match existing.as_ref() {
        Some((id,role,_)) if role=="driver"=>*id,
        Some(_)=>return Err(AppError::Conflict("Phone belongs to an incompatible or inactive identity".into())),
        None=>sqlx::query_scalar("INSERT INTO users(phone,full_name,hashed_password,role,is_verified) VALUES($1,$2,'!whatsapp-otp-only','driver',FALSE) RETURNING id")
            .bind(&phone).bind(body.name.trim()).fetch_one(&mut *tx).await?,
    };
    let assigned: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM driver_employment_profiles WHERE driver_id=$1 AND released_at IS NULL
         UNION ALL SELECT 1 FROM transit_mixers WHERE driver_id=$1)",
    )
    .bind(driver)
    .fetch_one(&mut *tx)
    .await?;
    if assigned {
        return Err(AppError::Conflict(
            "Driver already has an employment record; use the audited management workflow".into(),
        ));
    }
    if existing.as_ref().is_some_and(|(_, _, active)| !active) {
        let released:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM driver_employment_profiles WHERE driver_id=$1 AND released_at IS NOT NULL)")
            .bind(driver).fetch_one(&mut *tx).await?;
        if !released {
            return Err(AppError::Conflict(
                "Inactive Driver identity requires administrative review".into(),
            ));
        }
    }
    match actor {
        DriverInviteActor::Plant(actor) if actor.role != "fleet_manager" => {
            super::plant_staff_manager::lock_authorization(&mut tx, actor, plant, "drivers")
                .await?;
        }
        DriverInviteActor::Central(admin, headers) => {
            super::control_center_routes::require_recent_step_up_using(&mut *tx, admin, headers)
                .await?;
            let eligible: Option<Uuid> = sqlx::query_scalar(
                "SELECT p.id FROM rmc_plants p JOIN users u ON u.id=p.owner_id
                 WHERE p.id=$1 AND p.is_active AND u.is_active AND u.role IN ('owner','plant_owner')
                   AND EXISTS(SELECT 1 FROM plant_listing_requests l WHERE l.plant_id=p.id AND l.status='APPROVED')
                 FOR SHARE OF p,u",
            )
            .bind(plant)
            .fetch_optional(&mut *tx)
            .await?;
            if eligible.is_none() {
                return Err(AppError::Conflict(
                    "An active approved plant and active owner are required".into(),
                ));
            }
        }
        DriverInviteActor::Plant(_) => {}
    }
    sqlx::query(
        "INSERT INTO driver_employment_profiles(plant_id,driver_id,is_active,employment_status) VALUES($1,$2,FALSE,'PENDING')
         ON CONFLICT(plant_id,driver_id) DO UPDATE SET is_active=FALSE,employment_status='PENDING',released_at=NULL,released_by=NULL,updated_at=NOW()",
    )
    .bind(plant)
    .bind(driver)
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE users SET is_active=TRUE,is_verified=FALSE WHERE id=$1 AND role='driver'")
        .bind(driver)
        .execute(&mut *tx)
        .await?;
    super::staff_lifecycle::revoke_in_tx(&mut tx, driver, actor_id).await?;
    sqlx::query("INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata) VALUES($1,'driver.invite','driver',$2,$3)")
        .bind(actor_id).bind(driver).bind(json!({"plant_id":plant,"reason":body.reason,"actor_role":actor_role})).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(
        json!({"success":true,"driver_id":driver,"status":"PENDING","message":"Driver must verify this phone using WhatsApp OTP before vehicle assignment."}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DriverStatus {
    pub active: bool,
    pub reason: String,
    #[serde(default)]
    pub terminate: bool,
}
pub async fn set_driver_status(
    State(state): State<AppState>,
    actor: AuthUser,
    Path((plant, driver)): Path<(Uuid, Uuid)>,
    Json(body): Json<DriverStatus>,
) -> Result<Json<Value>, AppError> {
    require_driver_management(
        &state,
        &actor,
        plant,
        super::staff_module_permissions::Action::Edit,
    )
    .await?;
    if !(10..=500).contains(&body.reason.trim().len()) {
        return Err(AppError::BadRequest(
            "Provide a reason of 10 to 500 characters".into(),
        ));
    }
    if body.terminate && body.active {
        return Err(AppError::BadRequest(
            "Termination cannot activate a Driver".into(),
        ));
    }
    let mut tx = state.db.begin().await?;
    let verified: Option<bool> = sqlx::query_scalar(
        "SELECT is_verified FROM users WHERE id=$1 AND role='driver' FOR UPDATE",
    )
    .bind(driver)
    .fetch_optional(&mut *tx)
    .await?;
    if verified.is_none() || (body.active && verified != Some(true)) {
        return Err(AppError::Forbidden(
            "Verified Driver identity required before activation".into(),
        ));
    }
    if actor.role != "fleet_manager" {
        super::plant_staff_manager::lock_authorization(&mut tx, &actor, plant, "drivers").await?;
    }
    let previous:Option<String>=sqlx::query_scalar("SELECT employment_status FROM driver_employment_profiles d WHERE plant_id=$1 AND driver_id=$2 AND released_at IS NULL
        AND NOT EXISTS(SELECT 1 FROM driver_employment_profiles other WHERE other.driver_id=$2 AND other.plant_id<>$1 AND other.released_at IS NULL) FOR UPDATE")
        .bind(plant).bind(driver).fetch_optional(&mut *tx).await?;
    let previous = previous.ok_or_else(|| {
        AppError::Forbidden(
            "Driver does not have exclusive current employment in this plant".into(),
        )
    })?;
    let next = if body.terminate {
        "TERMINATED"
    } else if body.active {
        "ACTIVE"
    } else {
        "SUSPENDED"
    };
    let changed=sqlx::query("UPDATE driver_employment_profiles SET is_active=$3,employment_status=$4,
        released_at=CASE WHEN $5 THEN clock_timestamp() ELSE NULL END,released_by=CASE WHEN $5 THEN $6 ELSE NULL END,updated_at=NOW()
        WHERE plant_id=$1 AND driver_id=$2 AND released_at IS NULL")
        .bind(plant).bind(driver).bind(body.active).bind(next).bind(body.terminate).bind(actor.user_id).execute(&mut *tx).await?;
    if changed.rows_affected() != 1 {
        return Err(AppError::NotFound(
            "Driver is not assigned to this plant".into(),
        ));
    }
    sqlx::query("UPDATE users SET is_active=$2 WHERE id=$1 AND role='driver'")
        .bind(driver)
        .bind(body.active)
        .execute(&mut *tx)
        .await?;
    super::staff_lifecycle::revoke_in_tx(&mut tx, driver, actor.user_id).await?;
    if body.terminate {
        sqlx::query("UPDATE transit_mixers SET driver_id=NULL WHERE plant_id=$1 AND driver_id=$2")
            .bind(plant)
            .bind(driver)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata) VALUES($1,$2,'driver',$3,$4)")
        .bind(actor.user_id).bind(if body.terminate{"driver.access.terminate"}else if body.active{"driver.access.reactivate"}else{"driver.access.suspend"}).bind(driver)
        .bind(json!({"plant_id":plant,"reason":body.reason,"actor_role":actor.role,"previous_status":previous,"new_status":next})).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({"success":true})))
}

fn bounded_optional(
    value: Option<String>,
    max: usize,
    field: &str,
) -> Result<Option<String>, AppError> {
    let value = value
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    if value.as_ref().is_some_and(|s| s.len() > max) {
        return Err(AppError::BadRequest(format!("{field} is too long")));
    }
    Ok(value)
}
fn normalized_phone(value: &str) -> Result<String, AppError> {
    // Discard visual formatting only, never arbitrary user-controlled characters:
    // silently stripping letters can target a different verified driver account.
    let trimmed = value.trim();
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '+' | ' ' | '-' | '(' | ')'))
        || trimmed.matches('+').count() > 1
        || (trimmed.contains('+') && !trimmed.starts_with('+'))
    {
        return Err(AppError::BadRequest(
            "Enter a valid registered driver mobile number".into(),
        ));
    }
    let phone: String = trimmed.chars().filter(|c| c.is_ascii_digit()).collect();
    let canonical = if phone.len() == 10 {
        format!("91{phone}")
    } else {
        phone
    };
    if !(10..=15).contains(&canonical.len()) {
        return Err(AppError::BadRequest(
            "Enter a valid registered driver mobile number".into(),
        ));
    }
    Ok(canonical)
}
fn validate_contact(value: Option<String>) -> Result<Option<String>, AppError> {
    let Some(phone) = bounded_optional(value, 20, "Emergency contact")? else {
        return Ok(None);
    };
    if !phone
        .chars()
        .all(|c| c.is_ascii_digit() || c == '+' || c == '-' || c == ' ')
        || phone.chars().filter(|c| c.is_ascii_digit()).count() < 10
        || phone.chars().filter(|c| c.is_ascii_digit()).count() > 15
    {
        return Err(AppError::BadRequest(
            "Invalid emergency contact number".into(),
        ));
    }
    Ok(Some(phone))
}

// Plant-entered licence details are not government-verified by this endpoint.
// Keep both values optional so existing profiles and partial onboarding remain readable.
fn validate_driving_licence(
    number: Option<String>,
    valid_until: Option<String>,
) -> Result<(Option<String>, Option<NaiveDate>), AppError> {
    let number = bounded_optional(number, 32, "Driving licence number")?;
    let number = number.map(|value| value.to_ascii_uppercase());
    fn allowed_character(c: char) -> bool {
        c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '/')
    }
    if number
        .as_ref()
        .is_some_and(|value| value.len() < 5 || !value.chars().all(allowed_character))
    {
        return Err(AppError::BadRequest(
            "Invalid driving licence number".into(),
        ));
    }
    let date = match valid_until {
        Some(raw) => Some(
            NaiveDate::parse_from_str(raw.trim(), "%Y-%m-%d")
                .map_err(|_| AppError::BadRequest("Licence validity must be YYYY-MM-DD".into()))?,
        ),
        None => None,
    };
    if date.is_some() && number.is_none() {
        return Err(AppError::BadRequest(
            "Licence number is required when validity is provided".into(),
        ));
    }
    Ok((number, date))
}

pub async fn save_driver_profile(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path(plant_id): Path<Uuid>,
    Json(input): Json<UpsertDriverProfile>,
) -> Result<impl IntoResponse, AppError> {
    require_driver_management(
        &state,
        &auth_user,
        plant_id,
        super::staff_module_permissions::Action::View,
    )
    .await?;
    let phone = normalized_phone(&input.phone)?;
    let employee_id = input.employee_id.trim().to_ascii_uppercase();
    if employee_id.len() < 2
        || employee_id.len() > 50
        || !employee_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(AppError::BadRequest(
            "Employee ID must use 2-50 letters, digits, _ or -".into(),
        ));
    }
    let date = NaiveDate::parse_from_str(&input.company_joining_date, "%Y-%m-%d")
        .map_err(|_| AppError::BadRequest("Joining date must be YYYY-MM-DD".into()))?;
    if date > Utc::now().date_naive() {
        return Err(AppError::BadRequest(
            "Joining date cannot be in the future".into(),
        ));
    }
    if !(0..=960).contains(&input.total_driving_experience_months) {
        return Err(AppError::BadRequest(
            "Experience must be between 0 and 960 months".into(),
        ));
    }
    let blood_group = bounded_optional(input.blood_group, 3, "Blood group")?;
    if blood_group
        .as_ref()
        .is_some_and(|v| !["A+", "A-", "B+", "B-", "AB+", "AB-", "O+", "O-"].contains(&v.as_str()))
    {
        return Err(AppError::BadRequest("Unsupported blood group".into()));
    }
    let (licence_number, licence_valid_until) = if input.update_driving_licence {
        validate_driving_licence(
            input.driving_licence_number,
            input.driving_licence_valid_until,
        )?
    } else {
        (None, None)
    };
    let ec1_name = bounded_optional(input.emergency_contact_1_name, 120, "Contact 1 name")?;
    let ec2_name = bounded_optional(input.emergency_contact_2_name, 120, "Contact 2 name")?;
    let ec1_phone = validate_contact(input.emergency_contact_1_phone)?;
    let ec2_phone = validate_contact(input.emergency_contact_2_phone)?;

    let mut tx = state.db.begin().await?;
    let driver_id: Uuid = sqlx::query_scalar(
        "SELECT id FROM users WHERE regexp_replace(phone, '[^0-9]', '', 'g') = $1 AND role='driver' AND is_active=TRUE AND is_verified=TRUE FOR UPDATE",
    ).bind(&phone).fetch_optional(&mut *tx).await?
        .ok_or_else(|| AppError::NotFound("Registered active driver not found; complete driver WhatsApp registration first".into()))?;

    let cross_plant: bool = sqlx::query_scalar(
        r#"SELECT EXISTS(
            SELECT 1 FROM driver_employment_profiles WHERE driver_id=$1 AND plant_id<>$2 AND released_at IS NULL
            UNION ALL
            SELECT 1 FROM transit_mixers WHERE driver_id=$1 AND plant_id<>$2
        )"#,
    ).bind(driver_id).bind(plant_id).fetch_one(&mut *tx).await?;
    if cross_plant {
        return Err(AppError::Conflict(
            "Driver is already assigned to another plant".into(),
        ));
    }
    let released:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM driver_employment_profiles WHERE plant_id=$1 AND driver_id=$2 AND released_at IS NOT NULL)")
        .bind(plant_id).bind(driver_id).fetch_one(&mut *tx).await?;
    if released {
        return Err(AppError::Conflict(
            "Released employment requires a new invitation and verified claim".into(),
        ));
    }
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM driver_employment_profiles WHERE plant_id=$1 AND driver_id=$2)",
    ).bind(plant_id).bind(driver_id).fetch_one(&mut *tx).await?;
    require_driver_management(
        &state,
        &auth_user,
        plant_id,
        if exists {
            super::staff_module_permissions::Action::Edit
        } else {
            super::staff_module_permissions::Action::Create
        },
    )
    .await?;
    if auth_user.role != "fleet_manager" {
        super::plant_staff_manager::lock_authorization(&mut tx, &auth_user, plant_id, "drivers")
            .await?;
    }
    if let Some(mixer_id) = input.transit_mixer_id {
        if matches!(auth_user.role.as_str(), "owner" | "plant_owner") {
            super::plant_staff_manager::require_owner(&state, &auth_user, plant_id).await?;
        } else if auth_user.role == "fleet_manager" {
            super::staff_module_permissions::require(
                &state,
                &auth_user,
                plant_id,
                "fleet_availability",
                super::staff_module_permissions::Action::Edit,
            )
            .await?;
        } else {
            super::plant_staff_manager::lock_authorization(&mut tx, &auth_user, plant_id, "fleet")
                .await?;
        }
        let other: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM transit_mixers WHERE plant_id=$1 AND driver_id=$2 AND id<>$3)",
        ).bind(plant_id).bind(driver_id).bind(mixer_id).fetch_one(&mut *tx).await?;
        if other {
            return Err(AppError::Conflict(
                "Driver already has another mixer. Reassign it in Fleet first".into(),
            ));
        }
        let result = sqlx::query(
            "UPDATE transit_mixers SET driver_id=$1 WHERE id=$2 AND plant_id=$3 AND (driver_id IS NULL OR driver_id=$1)",
        ).bind(driver_id).bind(mixer_id).bind(plant_id).execute(&mut *tx).await?;
        if result.rows_affected() != 1 {
            return Err(AppError::Conflict(
                "Mixer is unavailable or belongs to a different plant".into(),
            ));
        }
    }

    let update = sqlx::query(
        r#"INSERT INTO driver_employment_profiles
          (plant_id,driver_id,employee_code,company_joining_date,total_driving_experience_months,
           blood_group,emergency_contact_1_name,emergency_contact_1_phone,
           emergency_contact_2_name,emergency_contact_2_phone,
           driving_licence_number,driving_licence_valid_until,is_active,employment_status,updated_at)
          VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,TRUE,'ACTIVE',NOW())
          ON CONFLICT(plant_id,driver_id) DO UPDATE SET
          employee_code=EXCLUDED.employee_code, company_joining_date=EXCLUDED.company_joining_date,
          total_driving_experience_months=EXCLUDED.total_driving_experience_months,
          blood_group=EXCLUDED.blood_group,
          emergency_contact_1_name=EXCLUDED.emergency_contact_1_name,
          emergency_contact_1_phone=EXCLUDED.emergency_contact_1_phone,
          emergency_contact_2_name=EXCLUDED.emergency_contact_2_name,
          emergency_contact_2_phone=EXCLUDED.emergency_contact_2_phone,
          driving_licence_number=CASE WHEN $13 THEN EXCLUDED.driving_licence_number
                                      ELSE driver_employment_profiles.driving_licence_number END,
          driving_licence_valid_until=CASE WHEN $13 THEN EXCLUDED.driving_licence_valid_until
                                          ELSE driver_employment_profiles.driving_licence_valid_until END,
          is_active=TRUE,employment_status='ACTIVE',updated_at=NOW()"#,
    )
    .bind(plant_id)
    .bind(driver_id)
    .bind(&employee_id)
    .bind(date)
    .bind(input.total_driving_experience_months)
    .bind(&blood_group)
    .bind(&ec1_name)
    .bind(&ec1_phone)
    .bind(&ec2_name)
    .bind(&ec2_phone)
    .bind(&licence_number)
    .bind(licence_valid_until)
    .bind(input.update_driving_licence)
    .execute(&mut *tx)
    .await;
    if let Err(err) = update {
        if err
            .as_database_error()
            .is_some_and(|e| e.is_unique_violation())
        {
            return Err(AppError::Conflict(
                "Employee ID already belongs to another driver in this plant".into(),
            ));
        }
        return Err(err.into());
    }
    let mut changed_fields = vec![
        "employment",
        "blood_group",
        "emergency_contacts",
        "mixer_assignment",
    ];
    if input.update_driving_licence {
        changed_fields.push("driving_licence");
    }
    sqlx::query(
        r#"INSERT INTO driver_employment_audit
           (plant_id,driver_id,actor_user_id,action,changed_fields)
           VALUES ($1,$2,$3,$4,$5)"#,
    )
    .bind(plant_id)
    .bind(driver_id)
    .bind(auth_user.user_id)
    .bind(if exists { "UPDATED" } else { "CREATED" })
    .bind(changed_fields)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(
        json!({"success": true, "driver_id": driver_id, "message": "Driver profile saved"}),
    ))
}

#[cfg(test)]
mod tests {
    use super::{experience_label, validate_driving_licence, UpsertDriverProfile};
    #[test]
    fn experience_months_display() {
        assert_eq!(experience_label(Some(102)), "8 Years 6 Months");
        assert_eq!(experience_label(Some(12)), "1 Year");
        assert_eq!(experience_label(Some(1)), "1 Month");
        assert_eq!(experience_label(None), "Not provided");
    }
    #[test]
    fn licence_validation_preserves_optional_and_expired_records() {
        assert_eq!(validate_driving_licence(None, None).unwrap(), (None, None));
        let valid =
            validate_driving_licence(Some("mh01 2024 123456".into()), Some("2030-01-15".into()))
                .unwrap();
        assert_eq!(valid.0, Some("MH01 2024 123456".into()));
        let missing_number = validate_driving_licence(None, Some("2030-01-15".into()));
        assert!(missing_number.is_err());
        let invalid_date =
            validate_driving_licence(Some("MH012024123456".into()), Some("not-a-date".into()));
        assert!(invalid_date.is_err());
        let unsafe_number = validate_driving_licence(Some("bad<script>".into()), None);
        assert!(unsafe_number.is_err());
        let expired =
            validate_driving_licence(Some("MH012024123456".into()), Some("2020-01-15".into()));
        assert!(expired.is_ok());
    }
    #[test]
    fn legacy_driver_save_cannot_clear_licence_by_omission() {
        let legacy = serde_json::json!({
            "phone": "+919876543210",
            "employee_id": "EMP-01",
            "company_joining_date": "2026-01-10",
            "total_driving_experience_months": 48
        });
        let old: UpsertDriverProfile = serde_json::from_value(legacy.clone()).unwrap();
        assert!(!old.update_driving_licence);
        let mut updated = legacy;
        updated["update_driving_licence"] = serde_json::json!(true);
        updated["driving_licence_number"] = serde_json::json!("MH012024123456");
        updated["driving_licence_valid_until"] = serde_json::json!("2030-01-15");
        let new: UpsertDriverProfile = serde_json::from_value(updated).unwrap();
        assert!(new.update_driving_licence);
    }
    #[test]
    fn phone_normalization() {
        assert_eq!(
            super::normalized_phone("+91 98765 43210").unwrap(),
            "919876543210"
        );
        assert!(super::normalized_phone("12").is_err());
        assert_eq!(
            super::normalized_phone("(98765) 43210").unwrap(),
            "919876543210"
        );
        assert!(super::normalized_phone("hello9876543210").is_err());
        assert!(super::normalized_phone("98765+43210").is_err());
        assert!(super::normalized_phone("+91+9876543210").is_err());
        assert!(super::normalized_phone("98765\\n43210").is_err());
    }
}
