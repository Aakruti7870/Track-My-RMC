mod support;
use axum::{
    extract::{Path, Query, State},
    http::{header::AUTHORIZATION, HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use sqlx::PgPool;
use trackmyrmc_backend::{
    auth::{account_sessions::header_session_jti, jwt::generate_token, refresh, AuthUser},
    config::AppConfig,
    error::AppError,
    routes::{
        customer_services, driver_routes, hr_routes, master_data_routes, owner_dispatches,
        owner_routes, staff_collections, staff_routes, supervisor_incidents,
    },
    state::AppState,
};
use uuid::Uuid;

fn state(db: PgPool) -> AppState {
    AppState::new(
        db,
        AppConfig {
            database_url: String::new(),
            jwt_secret: "test-only".repeat(10),
            jwt_expiration_hours: 1,
            port: 8000,
            host: "127.0.0.1".into(),
            cors_allowed_origins: vec![],
            environment: "test".into(),
            meta_whatsapp_token: None,
            meta_whatsapp_phone_number_id: None,
            meta_whatsapp_waba_id: None,
            meta_graph_api_version: "v26.0".into(),
            email_api_key: None,
            email_from_address: "test@example.invalid".into(),
            otp_pepper: "test-only".repeat(8),
            totp_keyring: trackmyrmc_backend::auth::totp_storage::TotpKeyring::for_test_fixtures(),
            otp_expiration_minutes: 5,
            otp_cooldown_seconds: 60,
            otp_max_verification_attempts: 3,
            play_signing_sha256: None,
            play_review_access_code: None,
            google_places_api_key: None,
        },
    )
}

fn user(id: Uuid, role: &str) -> AuthUser {
    AuthUser {
        user_id: id,
        role: role.to_string(),
        phone: "".to_string(),
        email: None,
    }
}

async fn create_user(db: &PgPool, role: &str) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO users (phone, hashed_password, full_name, role) VALUES ($1, 'test', $2, $3) RETURNING id",
    ).bind(&Uuid::new_v4().simple().to_string()[..16]).bind(format!("Test {role}")).bind(role)
     .fetch_one(db).await.expect("create user")
}

async fn create_plant(db: &PgPool, owner: Uuid) -> Uuid {
    let code = Uuid::new_v4().simple().to_string();
    sqlx::query_scalar(
        "INSERT INTO rmc_plants (owner_id, name, code, latitude, longitude, address_line, city, state, pincode, contact_phone) VALUES ($1, 'Test Plant', $2, 0, 0, 'Test', 'Test', 'Test', '0', '0') RETURNING id",
    ).bind(owner).bind(code).fetch_one(db).await.expect("create plant")
}

async fn create_order(db: &PgPool, customer: Uuid, plant: Uuid) -> Uuid {
    let site: Uuid = sqlx::query_scalar(
        "INSERT INTO customer_sites (customer_id, name, address_line, city, state, pincode, latitude, longitude, contact_person, contact_phone) VALUES ($1, 'Site', 'Test', 'Test', 'Test', '0', 0, 0, 'Test', '0') RETURNING id",
    ).bind(customer).fetch_one(db).await.expect("create site");
    sqlx::query_scalar(
        "INSERT INTO orders (order_number, customer_id, plant_id, site_id, concrete_grade, total_quantity_m3, delivery_date, delivery_time_slot, total_amount, status) VALUES ($1, $2, $3, $4, 'M25', 6, CURRENT_DATE, 'AM', 100, 'confirmed') RETURNING id",
    ).bind(format!("TEST-{}", Uuid::new_v4())).bind(customer).bind(plant).bind(site)
      .fetch_one(db).await.expect("create order")
}

#[sqlx::test]
async fn collection_is_real_scoped_and_matches_mobile_contract(db: PgPool) {
    let owner = create_user(&db, "owner").await;
    let dispatcher = create_user(&db, "dispatcher").await;
    let outside = create_user(&db, "dispatcher").await;
    let customer = create_user(&db, "customer").await;
    let plant = create_plant(&db, owner).await;
    let _order = create_order(&db, customer, plant).await;
    sqlx::query("INSERT INTO plant_staff (plant_id,user_id,role,is_active) VALUES ($1,$2,'dispatcher',TRUE)")
        .bind(plant).bind(dispatcher).execute(&db).await.unwrap();
    support::approve_fixture_assignments(&db).await;
    let app = state(db);
    let resp = staff_collections::get_staff_collection(
        State(app.clone()),
        user(dispatcher, "dispatcher"),
        Path("dispatch".to_string()),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(resp["title"], "Dispatch Queue");
    assert_eq!(resp["items"].as_array().unwrap().len(), 1);
    assert!(resp["items"][0]["primary"]
        .as_str()
        .unwrap()
        .contains("M25"));
    assert!(resp["items"][0]["nav"]
        .as_str()
        .unwrap()
        .starts_with("/dispatch-order/"));

    let home = staff_routes::get_staff_home(State(app.clone()), user(dispatcher, "dispatcher"))
        .await
        .unwrap()
        .into_response();
    let data: serde_json::Value =
        serde_json::from_slice(&axum::body::to_bytes(home.into_body(), 10000).await.unwrap())
            .unwrap();
    assert_eq!(data["role"], "dispatcher");
    assert_eq!(data["primary"]["kind"], "dispatch");
    assert_eq!(data["kpis"].as_array().unwrap().len(), 3);
    assert!(
        data["metrics"]["today_attendance"].is_null(),
        "Dispatcher has no plant-wide workforce grant"
    );

    assert!(matches!(
        staff_collections::get_staff_collection(
            State(app.clone()),
            user(outside, "dispatcher"),
            Path("orders".to_owned())
        )
        .await,
        Err(AppError::Forbidden(_))
    ));
    assert!(matches!(
        staff_collections::get_staff_collection(
            State(app.clone()),
            user(customer, "customer"),
            Path("orders".to_owned())
        )
        .await,
        Err(AppError::Forbidden(_))
    ));
    assert!(matches!(
        staff_collections::get_staff_collection(
            State(app.clone()),
            user(dispatcher, "dispatcher"),
            Path("invoices".to_owned())
        )
        .await,
        Err(AppError::Forbidden(_))
    ));
    let owner_view = staff_collections::get_staff_collection(
        State(app),
        user(owner, "owner"),
        Path("orders".to_owned()),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(owner_view["items"].as_array().unwrap().len(), 1);
}

#[sqlx::test]
async fn multi_plant_owner_sees_only_owned_plants_and_orders(db: PgPool) {
    let owner = create_user(&db, "plant_owner").await;
    let unrelated_owner = create_user(&db, "owner").await;
    let customer = create_user(&db, "customer").await;
    let p1 = create_plant(&db, owner).await;
    let p2 = create_plant(&db, owner).await;
    let p3 = create_plant(&db, unrelated_owner).await;
    create_order(&db, customer, p1).await;
    create_order(&db, customer, p2).await;
    create_order(&db, customer, p3).await;

    let app = state(db);
    // Force PostgreSQL to parse and execute every registered collection query,
    // including empty invoice, ledger, inventory and incident data sets.
    for kind in [
        "orders",
        "dispatch",
        "production",
        "quality",
        "incidents",
        "fleet",
        "drivers",
        "invoices",
        "ledger",
        "inventory",
        "plants",
    ] {
        let collection = staff_collections::get_staff_collection(
            State(app.clone()),
            user(owner, "plant_owner"),
            Path(kind.to_string()),
        )
        .await
        .expect("all reference collections should execute")
        .0;
        assert!(
            collection["items"].is_array(),
            "invalid contract for {kind}"
        );
    }

    let result = staff_collections::get_staff_collection(
        State(app.clone()),
        user(owner, "plant_owner"),
        Path("orders".into()),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(result["items"].as_array().unwrap().len(), 2);

    let plants = staff_collections::get_staff_collection(
        State(app),
        user(owner, "plant_owner"),
        Path("plants".into()),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(plants["items"].as_array().unwrap().len(), 2);
}

#[sqlx::test]
async fn owner_disabled_grants_block_staff_collections_but_not_owner(db: PgPool) {
    let owner = create_user(&db, "owner").await;
    let customer = create_user(&db, "customer").await;
    let plant = create_plant(&db, owner).await;
    create_order(&db, customer, plant).await;
    let app = state(db.clone());

    for (role, kind, permission) in [
        ("admin", "orders", "dispatch_queue"),
        ("dispatcher", "dispatch", "dispatch_queue"),
        ("operator", "production", "production_queue"),
        ("supervisor", "incidents", "incidents"),
        ("accountant", "invoices", "billing_ledger"),
        ("quality_engineer", "quality", "quality_register"),
        ("fleet_manager", "fleet", "fleet_availability"),
        ("store_manager", "inventory", "material_inventory"),
    ] {
        let staff = create_user(&db, role).await;
        sqlx::query(
            "INSERT INTO plant_staff(plant_id,user_id,role,is_active) VALUES($1,$2,$3,TRUE)",
        )
        .bind(plant)
        .bind(staff)
        .bind(role)
        .execute(&db)
        .await
        .unwrap();
        support::approve_fixture_assignments(&db).await;

        // Default role ceiling permits the primary collection.
        let _ = staff_collections::get_staff_collection(
            State(app.clone()),
            user(staff, role),
            Path(kind.to_string()),
        )
        .await
        .expect("default role collection read");

        sqlx::query(
            "INSERT INTO plant_staff_module_permissions \
             (plant_id,user_id,module_key,can_view,can_edit,can_approve,updated_by) \
             VALUES($1,$2,$3,FALSE,FALSE,FALSE,$4) ON CONFLICT(plant_id,user_id,module_key) DO UPDATE SET can_view=FALSE,can_edit=FALSE,can_create=FALSE,can_export=FALSE,can_approve=FALSE",
        )
        .bind(plant)
        .bind(staff)
        .bind(permission)
        .bind(owner)
        .execute(&db)
        .await
        .unwrap();

        assert!(
            matches!(
                staff_collections::get_staff_collection(
                    State(app.clone()),
                    user(staff, role),
                    Path(kind.to_string())
                )
                .await,
                Err(AppError::Forbidden(_))
            ),
            "owner revocation must immediately deny collection: {role}/{kind}"
        );

        // A second plant/owner cannot impersonate this staff member.
        sqlx::query("UPDATE plant_staff SET is_active=FALSE WHERE plant_id=$1 AND user_id=$2")
            .bind(plant)
            .bind(staff)
            .execute(&db)
            .await
            .unwrap();
        assert!(matches!(
            staff_collections::get_staff_collection(
                State(app.clone()),
                user(staff, role),
                Path(kind.to_string())
            )
            .await,
            Err(AppError::Forbidden(_))
        ));
    }

    // Existing Owner reads must remain available, independently of staff grants.
    let owner_view = staff_collections::get_staff_collection(
        State(app),
        user(owner, "owner"),
        Path("orders".to_string()),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(owner_view["items"].as_array().unwrap().len(), 1);
}

#[sqlx::test]
async fn scoped_reports_show_real_counts_and_respect_owner_revocation(db: PgPool) {
    let owner = create_user(&db, "owner").await;
    let other_owner = create_user(&db, "owner").await;
    let supervisor = create_user(&db, "supervisor").await;
    let customer = create_user(&db, "customer").await;
    let plant = create_plant(&db, owner).await;
    let other = create_plant(&db, other_owner).await;
    create_order(&db, customer, plant).await;
    sqlx::query(
        "INSERT INTO plant_staff(plant_id,user_id,role,is_active) VALUES($1,$2,'supervisor',TRUE)",
    )
    .bind(plant)
    .bind(supervisor)
    .execute(&db)
    .await
    .unwrap();
    support::approve_fixture_assignments(&db).await;
    let app = state(db.clone());
    let response = master_data_routes::get_plant_summary(
        State(app.clone()),
        user(supervisor, "supervisor"),
        Path(plant),
    )
    .await
    .unwrap()
    .into_response();
    let body: serde_json::Value = serde_json::from_slice(
        &axum::body::to_bytes(response.into_body(), 20000)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(body["reports"][0]["status"], "1 total");
    assert_eq!(body["reports"].as_array().unwrap().len(), 4);
    assert!(body.get("salary").is_none());
    assert!(matches!(
        master_data_routes::get_plant_summary(
            State(app.clone()),
            user(supervisor, "supervisor"),
            Path(other)
        )
        .await,
        Err(AppError::Forbidden(_))
    ));
    sqlx::query(
        "INSERT INTO plant_staff_module_permissions \
         (plant_id,user_id,module_key,can_view,can_edit,can_approve,updated_by) \
         VALUES($1,$2,'plant_reports',FALSE,FALSE,FALSE,$3) ON CONFLICT(plant_id,user_id,module_key) DO UPDATE SET can_view=FALSE,can_edit=FALSE,can_create=FALSE,can_export=FALSE,can_approve=FALSE",
    )
    .bind(plant)
    .bind(supervisor)
    .bind(owner)
    .execute(&db)
    .await
    .unwrap();
    assert!(matches!(
        master_data_routes::get_plant_summary(
            State(app.clone()),
            user(supervisor, "supervisor"),
            Path(plant)
        )
        .await,
        Err(AppError::Forbidden(_))
    ));
    assert!(
        master_data_routes::get_plant_summary(State(app), user(owner, "owner"), Path(plant))
            .await
            .is_ok()
    );
}

#[sqlx::test]
async fn supervisors_see_roster_without_salaries_and_accountants_keep_pay_access(db: PgPool) {
    let owner = create_user(&db, "owner").await;
    let supervisor = create_user(&db, "supervisor").await;
    let accountant = create_user(&db, "accountant").await;
    let plant = create_plant(&db, owner).await;
    for (staff, role) in [(supervisor, "supervisor"), (accountant, "accountant")] {
        sqlx::query(
            "INSERT INTO plant_staff(plant_id,user_id,role,is_active) VALUES($1,$2,$3,TRUE)",
        )
        .bind(plant)
        .bind(staff)
        .bind(role)
        .execute(&db)
        .await
        .unwrap();
        support::approve_fixture_assignments(&db).await;
    }
    let app = state(db);

    let response = hr_routes::list_employees(State(app.clone()), user(supervisor, "supervisor"))
        .await
        .unwrap()
        .into_response();
    let body: serde_json::Value = serde_json::from_slice(
        &axum::body::to_bytes(response.into_body(), 20000)
            .await
            .unwrap(),
    )
    .unwrap();
    for staff in body["plants"][0]["employees"].as_array().unwrap() {
        assert!(staff["current_salary"].is_null());
        assert!(staff["salary_totals"].is_null());
        assert!(staff["profile"].is_object());
    }
    let response = hr_routes::get_employee_hr_profile(
        State(app.clone()),
        user(supervisor, "supervisor"),
        Path((plant, accountant)),
    )
    .await
    .unwrap()
    .into_response();
    let body: serde_json::Value = serde_json::from_slice(
        &axum::body::to_bytes(response.into_body(), 10000)
            .await
            .unwrap(),
    )
    .unwrap();
    assert!(body["employee"]["salary"].is_null());
    let response = hr_routes::get_employee_hr_profile(
        State(app),
        user(accountant, "accountant"),
        Path((plant, supervisor)),
    )
    .await
    .unwrap()
    .into_response();
    let body: serde_json::Value = serde_json::from_slice(
        &axum::body::to_bytes(response.into_body(), 10000)
            .await
            .unwrap(),
    )
    .unwrap();
    assert!(body["employee"]["salary"].is_object());
}

#[sqlx::test]
async fn owner_dispatch_register_matches_kpi_and_ignores_unrelated_plants(db: PgPool) {
    let owner = create_user(&db, "owner").await;
    let other_owner = create_user(&db, "owner").await;
    let customer = create_user(&db, "customer").await;
    let plant = create_plant(&db, owner).await;
    let outside = create_plant(&db, other_owner).await;
    let current = create_order(&db, customer, plant).await;
    let old = create_order(&db, customer, plant).await;
    let unrelated = create_order(&db, customer, outside).await;
    for (order, status, days_ago) in [
        (current, "dispatched", 0),
        (current, "delivered", 0),
        (old, "dispatched", 1),
        (unrelated, "dispatched", 0),
    ] {
        let load_number: i32 = sqlx::query_scalar(
            "SELECT COALESCE(MAX(load_number),0)+1 FROM order_loads WHERE order_id=$1",
        )
        .bind(order)
        .fetch_one(&db)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO order_loads(order_id,load_number,quantity_m3,status,dispatched_at)
             VALUES($1,$2,3,$3,NOW()-($4 * INTERVAL '1 day'))",
        )
        .bind(order)
        .bind(load_number)
        .bind(status)
        .bind(days_ago)
        .execute(&db)
        .await
        .unwrap();
    }
    let app = state(db);
    let dashboard = owner_routes::get_owner_home(State(app.clone()), user(owner, "owner"))
        .await
        .unwrap()
        .into_response();
    let bytes = axum::body::to_bytes(dashboard.into_body(), 50_000)
        .await
        .unwrap();
    let data: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let page = owner_dispatches::today(
        State(app),
        user(owner, "owner"),
        Query(owner_dispatches::DispatchPage::default()),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(data["cards"]["dispatched_loads"], 2);
    assert_eq!(page["total"], data["cards"]["dispatched_loads"]);
    assert_eq!(page["loads"].as_array().unwrap().len(), 2);
    assert!(page["loads"]
        .as_array()
        .unwrap()
        .iter()
        .any(|load| load["status"] == "DELIVERED"));
    assert!(page["loads"].as_array().unwrap().iter().all(|load| {
        load["plant_name"] == "Test Plant" && load["order_id"] == current.to_string()
    }));
}

#[sqlx::test]
async fn supervisor_can_acknowledge_only_assigned_incidents_and_owner_resolves(db: PgPool) {
    let owner = create_user(&db, "owner").await;
    let supervisor = create_user(&db, "supervisor").await;
    let outsider = create_user(&db, "supervisor").await;
    let driver = create_user(&db, "driver").await;
    let customer = create_user(&db, "customer").await;
    let plant = create_plant(&db, owner).await;
    let order = create_order(&db, customer, plant).await;
    sqlx::query(
        "INSERT INTO plant_staff(plant_id,user_id,role,is_active)
         VALUES($1,$2,'supervisor',TRUE)",
    )
    .bind(plant)
    .bind(supervisor)
    .execute(&db)
    .await
    .unwrap();
    support::approve_fixture_assignments(&db).await;
    let load: Uuid = sqlx::query_scalar(
        "INSERT INTO order_loads(order_id,load_number,driver_id,quantity_m3)
         VALUES($1,1,$2,3) RETURNING id",
    )
    .bind(order)
    .bind(driver)
    .fetch_one(&db)
    .await
    .unwrap();
    let alert: Uuid = sqlx::query_scalar(
        "INSERT INTO driver_sos_alerts(driver_id,load_id,latitude,longitude,alert_type,status)
         VALUES($1,$2,19,73,'BREAKDOWN','OPEN') RETURNING id",
    )
    .bind(driver)
    .bind(load)
    .fetch_one(&db)
    .await
    .unwrap();
    let app = state(db.clone());
    let collection = staff_collections::get_staff_collection(
        State(app.clone()),
        user(supervisor, "supervisor"),
        Path("incidents".into()),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(
        collection["items"][0]["actions"][0]["key"],
        "acknowledge-incident",
    );
    let request = || {
        Json(
            serde_json::from_value(serde_json::json!({
                "reason": "Supervisor is assisting the stopped mixer."
            }))
            .unwrap(),
        )
    };
    assert!(matches!(
        supervisor_incidents::acknowledge(
            State(app.clone()),
            user(outsider, "supervisor"),
            Path(alert),
            request(),
        )
        .await,
        Err(AppError::Forbidden(_))
    ));
    let acknowledged = supervisor_incidents::acknowledge(
        State(app.clone()),
        user(supervisor, "supervisor"),
        Path(alert),
        request(),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(acknowledged["status"], "RESPONDING");
    let idempotent = supervisor_incidents::acknowledge(
        State(app.clone()),
        user(supervisor, "supervisor"),
        Path(alert),
        request(),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(idempotent["already_acknowledged"], true);
    let (status, owner_alerts): (String, i64) = sqlx::query_as(
        "SELECT a.status,(SELECT count(*) FROM notifications n
          WHERE n.user_id=$2 AND n.notification_type='incident_responding')
         FROM driver_sos_alerts a WHERE a.id=$1",
    )
    .bind(alert)
    .bind(owner)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(status, "RESPONDING");
    assert_eq!(owner_alerts, 1);
    owner_routes::resolve_incident(State(app), user(owner, "owner"), Path(alert))
        .await
        .unwrap();
    let status: String = sqlx::query_scalar("SELECT status FROM driver_sos_alerts WHERE id=$1")
        .bind(alert)
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(status, "RESOLVED");
}

#[sqlx::test]
async fn standalone_sos_without_location_stays_with_the_reporting_plant(db: PgPool) {
    let owner = create_user(&db, "owner").await;
    let other_owner = create_user(&db, "owner").await;
    let driver = create_user(&db, "driver").await;
    let plant = create_plant(&db, owner).await;
    let other_plant = create_plant(&db, other_owner).await;
    sqlx::query("INSERT INTO driver_employment_profiles(plant_id,driver_id) VALUES($1,$2)")
        .bind(plant)
        .bind(driver)
        .execute(&db)
        .await
        .unwrap();

    let app = state(db.clone());
    let payload = serde_json::from_value(serde_json::json!({
        "type": "Breakdown",
        "remark": "Mixer stopped in transit",
        "lat": null,
        "lng": null,
    }))
    .unwrap();
    let response = driver_routes::trigger_driver_sos(
        State(app.clone()),
        user(driver, "driver"),
        Json(payload),
    )
    .await
    .unwrap()
    .into_response();
    assert_eq!(response.status(), StatusCode::OK);

    sqlx::query(
        "UPDATE driver_employment_profiles SET is_active=FALSE,employment_status='TERMINATED',
         released_at=NOW(),released_by=$1 WHERE driver_id=$2",
    )
    .bind(owner)
    .bind(driver)
    .execute(&db)
    .await
    .unwrap();
    sqlx::query("INSERT INTO driver_employment_profiles(plant_id,driver_id) VALUES($1,$2)")
        .bind(other_plant)
        .bind(driver)
        .execute(&db)
        .await
        .unwrap();

    for (actor, expected_count) in [(owner, 1), (other_owner, 0)] {
        let response = owner_routes::list_owner_incidents(State(app.clone()), user(actor, "owner"))
            .await
            .unwrap()
            .into_response();
        let body = axum::body::to_bytes(response.into_body(), 10000)
            .await
            .unwrap();
        let data: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let incidents = data["incidents"].as_array().unwrap();
        assert_eq!(incidents.len(), expected_count);
        if let [incident] = incidents.as_slice() {
            assert_eq!(incident["alert_type"], "Breakdown");
            assert_eq!(incident["message"], "Mixer stopped in transit");
            assert!(incident["latitude"].is_null());
            assert!(incident["longitude"].is_null());
        }
    }
}

#[sqlx::test]
async fn service_enquiry_alerts_are_role_scoped_and_transactional(db: PgPool) {
    let customer = create_user(&db, "customer").await;
    let central_admin = create_user(&db, "central_admin").await;
    let authority = create_user(&db, "authority").await;
    let outsider = create_user(&db, "owner").await;
    let app = state(db.clone());
    let date = (chrono::Utc::now().date_naive() + chrono::Duration::days(2)).to_string();
    let payload = serde_json::json!({
        "service_type": "PUMP_RENTAL",
        "customer_name": "Test Customer",
        "contact_number": "9876543210",
        "location": "Synthetic test site",
        "required_date": date,
        "pump_type": "Line pump",
        "estimated_hours": 6,
    });
    let make_request =
        || Json(serde_json::from_value(payload.clone()).expect("valid pump enquiry"));
    assert!(matches!(
        customer_services::create(State(app.clone()), user(outsider, "owner"), make_request())
            .await,
        Err(AppError::Forbidden(_))
    ));
    let (code, created) =
        customer_services::create(State(app), user(customer, "customer"), make_request())
            .await
            .unwrap();
    assert_eq!(code, StatusCode::CREATED);
    assert_eq!(created["status"], "NEW");
    let enquiry_id: Uuid = serde_json::from_value(created["id"].clone()).unwrap();
    let notifications: Vec<Uuid> = sqlx::query_scalar(
        "SELECT user_id FROM notifications
         WHERE notification_type='service_enquiry' AND reference_id=$1",
    )
    .bind(enquiry_id.to_string())
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(notifications.len(), 2);
    assert!(notifications.contains(&central_admin));
    assert!(notifications.contains(&authority));
    assert!(!notifications.contains(&customer));
    assert!(!notifications.contains(&outsider));
}

#[sqlx::test]
async fn fleet_manager_and_owner_see_the_same_plant_driver_profile(db: PgPool) {
    let owner = create_user(&db, "owner").await;
    let other_owner = create_user(&db, "owner").await;
    let fleet_manager = create_user(&db, "fleet_manager").await;
    let assigned_driver = create_user(&db, "driver").await;
    let unrelated_driver = create_user(&db, "driver").await;
    let plant = create_plant(&db, owner).await;
    let other_plant = create_plant(&db, other_owner).await;
    sqlx::query(
        "INSERT INTO plant_staff(plant_id,user_id,role,is_active) VALUES($1,$2,'fleet_manager',TRUE)",
    )
    .bind(plant)
    .bind(fleet_manager)
    .execute(&db)
    .await
    .unwrap();
    sqlx::query("INSERT INTO driver_employment_profiles(plant_id,driver_id) VALUES($1,$2),($3,$4)")
        .bind(plant)
        .bind(assigned_driver)
        .bind(other_plant)
        .bind(unrelated_driver)
        .execute(&db)
        .await
        .unwrap();
    support::approve_fixture_assignments(&db).await;
    let app = state(db);
    for (actor, role) in [(fleet_manager, "fleet_manager"), (owner, "owner")] {
        let data = staff_collections::get_staff_collection(
            State(app.clone()),
            user(actor, role),
            Path("drivers".to_owned()),
        )
        .await
        .unwrap()
        .0;
        let roster = data["items"].as_array().unwrap();
        assert_eq!(roster.len(), 1);
        assert_eq!(roster[0]["id"], assigned_driver.to_string());
    }
}

#[sqlx::test]
async fn owner_production_view_reflects_operator_write_and_revocation(db: PgPool) {
    let owner = create_user(&db, "owner").await;
    let operator = create_user(&db, "operator").await;
    let customer = create_user(&db, "customer").await;
    let plant = create_plant(&db, owner).await;
    let order_id = create_order(&db, customer, plant).await;
    sqlx::query(
        "INSERT INTO plant_staff(plant_id,user_id,role,is_active) VALUES($1,$2,'operator',TRUE)",
    )
    .bind(plant)
    .bind(operator)
    .execute(&db)
    .await
    .unwrap();
    support::approve_fixture_assignments(&db).await;
    let app = state(db.clone());

    let change_grant = |edit: bool| {
        sqlx::query(
            "UPDATE plant_staff_module_permissions SET can_edit=$1
             WHERE plant_id=$2 AND user_id=$3 AND module_key='production_queue'",
        )
        .bind(edit)
        .bind(plant)
        .bind(operator)
        .execute(&db)
    };
    change_grant(false).await.unwrap();
    assert!(matches!(
        staff_routes::start_production(
            State(app.clone()),
            user(operator, "operator"),
            Path(order_id),
        )
        .await,
        Err(AppError::Forbidden(_))
    ));
    change_grant(true).await.unwrap();
    staff_routes::start_production(
        State(app.clone()),
        user(operator, "operator"),
        Path(order_id),
    )
    .await
    .unwrap();

    let data = staff_collections::get_staff_collection(
        State(app),
        user(owner, "owner"),
        Path("production".to_owned()),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(data["items"][0]["id"], order_id.to_string());
    assert_eq!(data["items"][0]["badge_status"], "in_production");
}

#[sqlx::test]
async fn adaptive_collection_grants_only_explicit_plant_reads_and_never_survives_suspension(
    db: PgPool,
) {
    let owner = create_user(&db, "owner").await;
    let staff = create_user(&db, "accountant").await;
    let other = create_user(&db, "accountant").await;
    let customer = create_user(&db, "customer").await;
    let plant = create_plant(&db, owner).await;
    let outside = create_plant(&db, owner).await;
    let order = create_order(&db, customer, plant).await;
    create_order(&db, customer, outside).await;
    sqlx::query("INSERT INTO plant_listing_requests(name,address,lat,lng,status,plant_id) VALUES('CI','CI',19,73,'APPROVED',$1)")
        .bind(plant).execute(&db).await.unwrap();
    sqlx::query("UPDATE users SET work_email_verified_at=clock_timestamp() WHERE id=$1")
        .bind(staff)
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO user_totp_credentials(user_id,secret_key,is_enabled) VALUES($1,'fixture-only',TRUE)")
        .bind(staff).execute(&db).await.unwrap();
    let assignment: Uuid = sqlx::query_scalar("INSERT INTO plant_staff(plant_id,user_id,role,is_active) VALUES($1,$2,'accountant',TRUE) RETURNING assignment_id")
        .bind(plant).bind(staff).fetch_one(&db).await.unwrap();
    sqlx::query("INSERT INTO plant_staff_adaptive_owner_approvals(plant_id,draft_version,user_id,assignment_id,owner_id,modules) VALUES($1,1,$2,$3,$4,ARRAY['dispatch_queue']::text[])")
        .bind(plant).bind(staff).bind(assignment).bind(owner).execute(&db).await.unwrap();
    sqlx::query("INSERT INTO plant_staff_adaptive_workspaces(plant_id,user_id,assignment_id,owner_id,draft_version,label,modules,activated_by) VALUES($1,$2,$3,$4,1,'Fixture combined',ARRAY['dispatch_queue']::text[],$4)")
        .bind(plant).bind(staff).bind(assignment).bind(owner).execute(&db).await.unwrap();
    let app = state(db.clone());
    let data = staff_collections::get_adaptive_collection(
        State(app.clone()),
        user(staff, "accountant"),
        Path("dispatch".into()),
    )
    .await
    .unwrap()
    .0;
    let items = data["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], order.to_string());
    assert!(items[0]["nav"].is_null());
    assert!(items[0]["actions"].as_array().unwrap().is_empty());
    assert!(trackmyrmc_backend::auth::middleware::check_role(
        &user(staff, "accountant"),
        &["dispatcher"]
    )
    .is_err());
    for kind in ["invoices", "quality", "users", "kyc", "drivers"] {
        assert!(matches!(
            staff_collections::get_adaptive_collection(
                State(app.clone()),
                user(staff, "accountant"),
                Path(kind.into())
            )
            .await,
            Err(AppError::Forbidden(_))
        ));
    }
    assert!(matches!(
        staff_collections::get_adaptive_collection(
            State(app.clone()),
            user(other, "accountant"),
            Path("dispatch".into())
        )
        .await,
        Err(AppError::Forbidden(_))
    ));
    sqlx::query("INSERT INTO plant_staff_module_permissions(plant_id,user_id,module_key,can_view,can_edit,can_approve,updated_by) VALUES($1,$2,'dispatch_queue',FALSE,FALSE,FALSE,$3) ON CONFLICT(plant_id,user_id,module_key) DO UPDATE SET can_view=FALSE,can_edit=FALSE,can_approve=FALSE,can_create=FALSE,can_export=FALSE")
        .bind(plant).bind(staff).bind(owner).execute(&db).await.unwrap();
    let remaining: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM plant_staff_adaptive_workspaces WHERE plant_id=$1 AND user_id=$2",
    )
    .bind(plant)
    .bind(staff)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(remaining, 0);
    sqlx::query("DELETE FROM plant_staff_module_permissions WHERE plant_id=$1 AND user_id=$2 AND module_key='dispatch_queue'")
        .bind(plant).bind(staff).execute(&db).await.unwrap();
    assert!(matches!(
        staff_collections::get_adaptive_collection(
            State(app.clone()),
            user(staff, "accountant"),
            Path("dispatch".into())
        )
        .await,
        Err(AppError::Forbidden(_))
    ));
    sqlx::query("INSERT INTO plant_staff_adaptive_owner_approvals(plant_id,draft_version,user_id,assignment_id,owner_id,modules) VALUES($1,2,$2,$3,$4,ARRAY['dispatch_queue']::text[])")
        .bind(plant).bind(staff).bind(assignment).bind(owner).execute(&db).await.unwrap();
    sqlx::query("INSERT INTO plant_staff_adaptive_workspaces(plant_id,user_id,assignment_id,owner_id,draft_version,label,modules,activated_by) VALUES($1,$2,$3,$4,2,'Fixture combined',ARRAY['dispatch_queue']::text[],$4)")
        .bind(plant).bind(staff).bind(assignment).bind(owner).execute(&db).await.unwrap();
    sqlx::query("UPDATE plant_staff SET employment_status='SUSPENDED',is_active=FALSE WHERE plant_id=$1 AND user_id=$2")
        .bind(plant).bind(staff).execute(&db).await.unwrap();
    sqlx::query("UPDATE plant_staff SET employment_status='ACTIVE',is_active=TRUE WHERE plant_id=$1 AND user_id=$2")
        .bind(plant).bind(staff).execute(&db).await.unwrap();
    assert!(matches!(
        staff_collections::get_adaptive_collection(
            State(app),
            user(staff, "accountant"),
            Path("dispatch".into())
        )
        .await,
        Err(AppError::Forbidden(_))
    ));
}

#[sqlx::test]
async fn adaptive_collection_catalog_queries_all_twenty_modules(db: PgPool) {
    let owner = create_user(&db, "owner").await;
    let staff = create_user(&db, "accountant").await;
    let plant = create_plant(&db, owner).await;
    let outside = create_plant(&db, owner).await;
    sqlx::query("INSERT INTO plant_listing_requests(name,address,lat,lng,status,plant_id) VALUES('CI','CI',19,73,'APPROVED',$1)")
        .bind(plant).execute(&db).await.unwrap();
    sqlx::query("UPDATE users SET work_email_verified_at=clock_timestamp() WHERE id=$1")
        .bind(staff)
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO user_totp_credentials(user_id,secret_key,is_enabled) VALUES($1,'fixture-only',TRUE)")
        .bind(staff).execute(&db).await.unwrap();
    let assignment: Uuid = sqlx::query_scalar("INSERT INTO plant_staff(plant_id,user_id,role,is_active) VALUES($1,$2,'accountant',TRUE) RETURNING assignment_id")
        .bind(plant).bind(staff).fetch_one(&db).await.unwrap();
    sqlx::query("INSERT INTO plant_staff_adaptive_owner_approvals(plant_id,draft_version,user_id,assignment_id,owner_id,modules) VALUES($1,1,$2,$3,$4,ARRAY['dispatch_queue','fleet_availability','challan_gate_pass','material_inventory','billing_ledger','payroll','production_queue','quality_register','mix_designs','diesel_ledger','suppliers','purchases','quotations','expenses','rate_cards','workforce','incidents','plant_reports','driver_roster','employee_master']::text[])")
        .bind(plant).bind(staff).bind(assignment).bind(owner).execute(&db).await.unwrap();
    sqlx::query("INSERT INTO plant_staff_adaptive_workspaces(plant_id,user_id,assignment_id,owner_id,draft_version,label,modules,activated_by) SELECT plant_id,user_id,assignment_id,owner_id,draft_version,'Fixture',modules,owner_id FROM plant_staff_adaptive_owner_approvals WHERE plant_id=$1")
        .bind(plant).execute(&db).await.unwrap();
    sqlx::query("INSERT INTO plant_suppliers(plant_id,name) VALUES($1,'Inside supplier'),($2,'Outside supplier')")
        .bind(plant).bind(outside).execute(&db).await.unwrap();
    let app = state(db.clone());
    for kind in [
        "dispatch",
        "production",
        "quality",
        "fleet",
        "inventory",
        "invoices",
        "ledger",
        "challans",
        "payroll",
        "mix-designs",
        "diesel",
        "suppliers",
        "purchases",
        "quotations",
        "expenses",
        "rate-cards",
        "workforce",
        "incidents",
        "reports",
        "driver-roster",
        "employees",
    ] {
        let data = staff_collections::get_adaptive_collection(
            State(app.clone()),
            user(staff, "accountant"),
            Path(kind.into()),
        )
        .await
        .unwrap_or_else(|e| panic!("collection {kind}: {e:?}"))
        .0;
        let items = data["items"].as_array().unwrap();
        assert!(items
            .iter()
            .all(|item| item["nav"].is_null()
                && item["actions"].as_array().is_some_and(Vec::is_empty)));
        if kind == "suppliers" {
            assert_eq!(items.len(), 1);
            assert_eq!(items[0]["primary"], "Inside supplier");
        }
    }
}

#[sqlx::test]
async fn adaptive_activation_requires_current_owner_approval_and_revocation_is_final(db: PgPool) {
    use trackmyrmc_backend::{
        auth::control_center::WebAdmin, routes::staff_adaptive_workspace as adaptive,
    };

    let owner = create_user(&db, "owner").await;
    let outsider = create_user(&db, "owner").await;
    let staff = create_user(&db, "accountant").await;
    let admin_id = create_user(&db, "central_admin").await;
    let plant = create_plant(&db, owner).await;
    let outside = create_plant(&db, outsider).await;
    let driver = create_user(&db, "driver").await;
    let customer = create_user(&db, "customer").await;
    let order = create_order(&db, customer, plant).await;
    let outside_order = create_order(&db, customer, outside).await;
    let mut alerts = Vec::new();
    for order_id in [order, outside_order] {
        let load: Uuid = sqlx::query_scalar(
            "INSERT INTO order_loads(order_id,load_number,driver_id,quantity_m3)
             VALUES($1,1,$2,3) RETURNING id",
        )
        .bind(order_id)
        .bind(driver)
        .fetch_one(&db)
        .await
        .unwrap();
        let alert: Uuid = sqlx::query_scalar(
            "INSERT INTO driver_sos_alerts(driver_id,load_id,latitude,longitude,alert_type,status)
             VALUES($1,$2,19,73,'BREAKDOWN','OPEN') RETURNING id",
        )
        .bind(driver)
        .bind(load)
        .fetch_one(&db)
        .await
        .unwrap();
        alerts.push(alert);
    }
    let request = || {
        Json(
            serde_json::from_value(serde_json::json!({
                "reason":"Authorized employee is arranging assistance"
            }))
            .unwrap(),
        )
    };
    sqlx::query("INSERT INTO plant_listing_requests(name,address,lat,lng,status,plant_id) VALUES('CI','CI',19,73,'APPROVED',$1)")
        .bind(plant).execute(&db).await.unwrap();
    for id in [owner, outsider, staff, admin_id] {
        sqlx::query("INSERT INTO user_totp_credentials(user_id,secret_key,is_enabled) VALUES($1,'fixture-only',TRUE)")
            .bind(id).execute(&db).await.unwrap();
    }
    sqlx::query("UPDATE users SET work_email_verified_at=clock_timestamp() WHERE id=$1")
        .bind(staff)
        .execute(&db)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO plant_staff(plant_id,user_id,role,is_active) VALUES($1,$2,'accountant',TRUE)",
    )
    .bind(plant)
    .bind(staff)
    .execute(&db)
    .await
    .unwrap();
    let permissions = vec![
        "plant.view".to_string(),
        "user.view".to_string(),
        "plant_owners.manage".to_string(),
    ];
    let token_hash = "a".repeat(64);
    sqlx::query(
        "INSERT INTO control_center_access(user_id,approved,permissions) VALUES($1,TRUE,$2)",
    )
    .bind(admin_id)
    .bind(&permissions)
    .execute(&db)
    .await
    .unwrap();
    sqlx::query("INSERT INTO control_center_sessions(user_id,token_hash,expires_at) VALUES($1,$2,NOW()+INTERVAL '1 hour')")
        .bind(admin_id).bind(&token_hash).execute(&db).await.unwrap();
    sqlx::query("INSERT INTO control_center_step_ups(user_id,token_hash,expires_at) VALUES($1,$2,NOW()+INTERVAL '5 minutes')")
        .bind(admin_id).bind(&token_hash).execute(&db).await.unwrap();
    let assignments = serde_json::json!([{
        "staff_user_id":staff,"label":"Combined","planned_email":"","modules":["dispatch_queue","incidents","production_queue"],
        "actions":["incidents.acknowledge","production.start","production.batch","production.complete"],"operational_roles":["accountant","supervisor","operator"],
        "default_operational_role":"accountant"
    }]);
    sqlx::query("INSERT INTO plant_staff_workspace_drafts(plant_id,version,requested_mode,assignments,updated_by) VALUES($1,1,'MULTI_ROLE',$2,$3)")
        .bind(plant).bind(assignments).bind(admin_id).execute(&db).await.unwrap();
    let app = state(db.clone());
    let bearer = |token: &str| {
        let mut headers = HeaderMap::new();
        headers.insert(AUTHORIZATION, format!("Bearer {token}").parse().unwrap());
        headers
    };
    let old_token =
        generate_token(staff, "accountant", "", None, &app.config.jwt_secret, 1).unwrap();
    let stale = bearer(&old_token);
    let install_session = |headers: &HeaderMap| {
        let db = db.clone();
        let jti = header_session_jti(headers, &app.config.jwt_secret, staff).unwrap();
        async move {
            sqlx::query("UPDATE users SET active_session_jti=$2 WHERE id=$1")
                .bind(staff)
                .bind(jti)
                .execute(&db)
                .await
                .unwrap();
        }
    };
    install_session(&stale).await;

    assert!(matches!(
        supervisor_incidents::acknowledge_adaptive(
            State(app.clone()),
            user(staff, "accountant"),
            Path(alerts[0]),
            stale.clone(),
            request(),
        )
        .await,
        Err(AppError::Forbidden(_))
    ));
    let activate = || {
        Json(
            serde_json::from_value(serde_json::json!({
                "version":1,"reason":"Owner requested combined workspace",
                "owner_authorized":true,"enabled":true
            }))
            .unwrap(),
        )
    };
    let admin = || WebAdmin {
        user: user(admin_id, "central_admin"),
        permissions: permissions.clone(),
        token_hash: token_hash.clone(),
    };
    assert!(matches!(
        adaptive::set_activation(State(app.clone()), admin(), Path(plant), activate()).await,
        Err(AppError::Forbidden(_))
    ));
    let owner_session = refresh::issue_after_auth(&app, owner, "owner", "", None, 1)
        .await
        .unwrap();
    let old_owner = bearer(&owner_session.token);
    let owner_session = refresh::issue_after_auth(&app, owner, "owner", "", None, 1)
        .await
        .unwrap();
    let owner_headers = bearer(&owner_session.token);
    let decision = |version, approve| {
        Json(
            serde_json::from_value(serde_json::json!({
                "version":version,"approve":approve,"reason":"Review of exact staff allocation"
            }))
            .unwrap(),
        )
    };
    assert!(matches!(
        adaptive::owner_decision(
            State(app.clone()),
            user(outsider, "owner"),
            Path(plant),
            owner_headers.clone(),
            decision(1, true)
        )
        .await,
        Err(AppError::Forbidden(_))
    ));
    assert!(matches!(
        adaptive::owner_decision(
            State(app.clone()),
            user(owner, "owner"),
            Path(plant),
            old_owner,
            decision(1, true),
        )
        .await,
        Err(AppError::Forbidden(_))
    ));
    let Json(approval) = adaptive::owner_decision(
        State(app.clone()),
        user(owner, "owner"),
        Path(plant),
        owner_headers.clone(),
        decision(1, true),
    )
    .await
    .unwrap();
    assert_eq!(approval["success"], true);
    let Json(activation) =
        adaptive::set_activation(State(app.clone()), admin(), Path(plant), activate())
            .await
            .unwrap();
    assert_eq!(activation["effective_mode"], "MULTI_ROLE_ACTIONS");
    assert_eq!(activation["version"], 2);
    let Json(preview) = trackmyrmc_backend::routes::staff_workspace_drafts::get_draft(
        State(app.clone()),
        admin(),
        Path(plant),
    )
    .await
    .unwrap();
    assert_eq!(
        preview["live_allocations"][0]["user_id"],
        serde_json::json!(staff)
    );
    assert_eq!(preview["live_allocations"][0]["default_role"], "accountant");
    assert!(preview.get("history").is_none());
    let issued = refresh::issue_after_auth(&app, staff, "accountant", "", None, 1)
        .await
        .unwrap();
    let current = bearer(&issued.token);
    assert!(matches!(
        supervisor_incidents::acknowledge_adaptive(
            State(app.clone()),
            user(staff, "accountant"),
            Path(alerts[0]),
            stale,
            request(),
        )
        .await,
        Err(AppError::Forbidden(_))
    ));

    assert!(adaptive::effective(&db, &user(staff, "accountant"))
        .await
        .unwrap()
        .is_some());
    let denied = supervisor_incidents::acknowledge_adaptive(
        State(app.clone()),
        user(staff, "accountant"),
        Path(alerts[0]),
        current.clone(),
        request(),
    )
    .await;
    assert!(matches!(denied, Err(AppError::Forbidden(_))));
    let switch = |version, role| {
        adaptive::switch_operational_role(
            State(app.clone()),
            user(staff, "accountant"),
            current.clone(),
            Json(
                serde_json::from_value(serde_json::json!({"version":version,"role":role})).unwrap(),
            ),
        )
    };
    assert!(matches!(
        switch(1, "dispatcher").await,
        Err(AppError::Forbidden(_))
    ));
    assert!(matches!(
        switch(2, "supervisor").await,
        Err(AppError::Forbidden(_))
    ));
    assert!(matches!(
        switch(1, "owner").await,
        Err(AppError::Forbidden(_))
    ));
    let start = |id| {
        staff_routes::start_adaptive_production(
            State(app.clone()),
            user(staff, "accountant"),
            Path(id),
            current.clone(),
        )
    };
    assert!(matches!(start(order).await, Err(AppError::Forbidden(_))));
    let Json(operator_context) = switch(1, "operator").await.unwrap();
    assert_eq!(operator_context["active_operational_role"], "operator");
    assert!(matches!(
        start(outside_order).await,
        Err(AppError::Forbidden(_))
    ));
    sqlx::query("UPDATE orders SET kyc_guard_required=TRUE WHERE id=$1")
        .bind(order)
        .execute(&db)
        .await
        .unwrap();
    assert!(matches!(start(order).await, Err(AppError::Forbidden(_))));
    sqlx::query("UPDATE orders SET kyc_guard_required=FALSE WHERE id=$1")
        .bind(order)
        .execute(&db)
        .await
        .unwrap();
    let collection = staff_collections::get_adaptive_collection(
        State(app.clone()),
        user(staff, "accountant"),
        Path("production".into()),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(collection["items"][0]["id"], order.to_string());
    assert_eq!(
        collection["items"][0]["actions"][0]["key"],
        "start-production"
    );
    let (first_start, repeated_start) = tokio::join!(start(order), start(order));
    first_start.unwrap();
    repeated_start.unwrap();
    let effects: (String, String, i64) = sqlx::query_as(
        "SELECT o.status,l.status,(SELECT COUNT(*) FROM audit_logs
           WHERE action='adaptive.production.start' AND resource_id=o.id::TEXT)
         FROM orders o JOIN order_loads l ON l.order_id=o.id WHERE o.id=$1",
    )
    .bind(order)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(effects, ("in_production".into(), "batching".into(), 1));
    let batch = |id, quantity: f64| {
        staff_routes::record_adaptive_batch(
            State(app.clone()),
            user(staff, "accountant"),
            Path(id),
            current.clone(),
            Json(
                serde_json::from_value(serde_json::json!({
                    "quantity":quantity,"request_id":"batch-fixture-001"
                }))
                .unwrap(),
            ),
        )
    };
    let complete = |id| {
        staff_routes::complete_adaptive_production(
            State(app.clone()),
            user(staff, "accountant"),
            Path(id),
            current.clone(),
        )
    };
    assert!(matches!(
        batch(outside_order, 6.0).await,
        Err(AppError::Forbidden(_))
    ));
    assert!(matches!(
        complete(outside_order).await,
        Err(AppError::Forbidden(_))
    ));
    assert!(matches!(complete(order).await, Err(AppError::Conflict(_))));
    let collection = staff_collections::get_adaptive_collection(
        State(app.clone()),
        user(staff, "accountant"),
        Path("production".into()),
    )
    .await
    .unwrap()
    .0;
    let actions = collection["items"][0]["actions"].as_array().unwrap();
    assert!(actions.iter().any(|a| a["key"] == "record-batch"));
    assert!(actions.iter().any(|a| a["key"] == "complete-production"));
    sqlx::query("INSERT INTO plant_mix_designs(plant_id,grade,cement_kg) VALUES($1,'M25',300)")
        .bind(plant)
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO plant_materials(plant_id,name,material_type,unit,current_stock) VALUES($1,'Cement','cement','kg',1000)")
        .bind(plant).execute(&db).await.unwrap();
    assert!(matches!(
        batch(order, 6.0).await,
        Err(AppError::Conflict(_))
    ));
    sqlx::query("UPDATE plant_materials SET current_stock=2000 WHERE plant_id=$1")
        .bind(plant)
        .execute(&db)
        .await
        .unwrap();
    let (first, retry) = tokio::join!(batch(order, 6.0), batch(order, 6.0));
    assert_eq!(first.unwrap().0["batch_id"], retry.unwrap().0["batch_id"]);
    assert!(matches!(
        batch(order, 5.0).await,
        Err(AppError::Conflict(_))
    ));
    let stock: i64 =
        sqlx::query_scalar("SELECT current_stock::bigint FROM plant_materials WHERE plant_id=$1")
            .bind(plant)
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(stock, 200);
    let (first, retry) = tokio::join!(complete(order), complete(order));
    first.unwrap();
    retry.unwrap();
    let audits: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM audit_logs WHERE action='adaptive.production.complete' AND resource_id=$1",
    )
    .bind(order.to_string())
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(audits, 1);
    let Json(active) = switch(1, "supervisor").await.unwrap();
    assert_eq!(active["active_operational_role"], "supervisor");
    assert!(matches!(
        batch(order, 6.0).await,
        Err(AppError::Forbidden(_))
    ));
    assert!(matches!(complete(order).await, Err(AppError::Forbidden(_))));
    let canonical: String = sqlx::query_scalar("SELECT role FROM users WHERE id=$1")
        .bind(staff)
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(canonical, "accountant");
    let collection = staff_collections::get_adaptive_collection(
        State(app.clone()),
        user(staff, "accountant"),
        Path("incidents".into()),
    )
    .await
    .unwrap()
    .0;
    let items = collection["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], alerts[0].to_string());
    assert_eq!(items[0]["actions"][0]["key"], "acknowledge-incident");
    assert!(matches!(
        supervisor_incidents::acknowledge_adaptive(
            State(app.clone()),
            user(staff, "accountant"),
            Path(alerts[1]),
            current.clone(),
            request(),
        )
        .await,
        Err(AppError::Forbidden(_))
    ));
    assert!(matches!(
        supervisor_incidents::acknowledge(
            State(app.clone()),
            user(staff, "accountant"),
            Path(alerts[0]),
            request(),
        )
        .await,
        Err(AppError::Forbidden(_))
    ));
    let acknowledge = || {
        supervisor_incidents::acknowledge_adaptive(
            State(app.clone()),
            user(staff, "accountant"),
            Path(alerts[0]),
            current.clone(),
            request(),
        )
    };
    let (first, second) = tokio::join!(acknowledge(), acknowledge());
    let first = first.unwrap().0;
    let second = second.unwrap().0;
    assert_eq!(first["status"], "RESPONDING");
    assert_eq!(second["status"], "RESPONDING");
    assert_ne!(
        first["already_acknowledged"] == true,
        second["already_acknowledged"] == true,
    );
    let audit_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM audit_logs WHERE user_id=$1 AND action='adaptive.incident.acknowledge'
         AND resource_id=$2",
    )
    .bind(staff)
    .bind(alerts[0].to_string())
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(audit_count, 1);
    let notifications: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM notifications WHERE user_id=$1
         AND notification_type='incident_responding' AND reference_id=$2",
    )
    .bind(owner)
    .bind(alerts[0].to_string())
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(notifications, 1);
    assert!(matches!(
        owner_routes::resolve_incident(
            State(app.clone()),
            user(staff, "accountant"),
            Path(alerts[0])
        )
        .await,
        Err(AppError::Forbidden(_))
    ));
    let renewed = refresh::rotate(&app, &issued.refresh_token).await.unwrap();
    let renewed_headers = bearer(&renewed.token);
    let effective = adaptive::effective(&db, &user(staff, "accountant"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        serde_json::to_value(effective).unwrap()["active_operational_role"],
        "supervisor"
    );
    assert!(matches!(
        switch(1, "accountant").await,
        Err(AppError::Forbidden(_))
    ));
    let Json(after_refresh) = supervisor_incidents::acknowledge_adaptive(
        State(app.clone()),
        user(staff, "accountant"),
        Path(alerts[0]),
        renewed_headers,
        request(),
    )
    .await
    .unwrap();
    assert_eq!(after_refresh["already_acknowledged"], true);
    let replacement = refresh::issue_after_auth(&app, staff, "accountant", "", None, 1)
        .await
        .unwrap();
    let replacement = bearer(&replacement.token);
    assert!(matches!(
        supervisor_incidents::acknowledge_adaptive(
            State(app.clone()),
            user(staff, "accountant"),
            Path(alerts[0]),
            replacement,
            request(),
        )
        .await,
        Err(AppError::Forbidden(_))
    ));
    assert!(matches!(
        switch(1, "accountant").await,
        Err(AppError::Forbidden(_))
    ));
    assert!(matches!(
        adaptive::owner_decision(
            State(app.clone()),
            user(owner, "owner"),
            Path(plant),
            owner_headers.clone(),
            decision(1, false),
        )
        .await,
        Err(AppError::Conflict(_))
    ));
    let Json(revocation) = adaptive::owner_decision(
        State(app.clone()),
        user(owner, "owner"),
        Path(plant),
        owner_headers,
        decision(2, false),
    )
    .await
    .unwrap();
    assert_eq!(revocation["success"], true);
    assert!(adaptive::effective(&db, &user(staff, "accountant"))
        .await
        .unwrap()
        .is_none());
    assert!(matches!(
        supervisor_incidents::acknowledge_adaptive(
            State(app.clone()),
            user(staff, "accountant"),
            Path(alerts[0]),
            current.clone(),
            request(),
        )
        .await,
        Err(AppError::Forbidden(_))
    ));
    assert!(matches!(start(order).await, Err(AppError::Forbidden(_))));
    assert!(
        adaptive::set_activation(State(app), admin(), Path(plant), activate())
            .await
            .is_err()
    );
}

#[sqlx::test]
async fn adaptive_inventory_fleet_and_dispatch_require_role_context_grant_and_atomic_checks(
    db: PgPool,
) {
    use axum::http::header::AUTHORIZATION;
    use trackmyrmc_backend::auth::{
        account_sessions::header_session_jti, control_center::WebAdmin, refresh,
    };
    use trackmyrmc_backend::routes::{
        business_routes::UpdateVehicleStatusPayload,
        staff_adaptive_workspace as adaptive, staff_collections,
        staff_routes::{self, AdaptiveInventoryAdjustPayload},
    };

    async fn insert_user(db: &PgPool, role: &str) -> Uuid {
        sqlx::query_scalar(
            "INSERT INTO users(phone,hashed_password,full_name,role) VALUES($1,'test','Collection Action Test',$2) RETURNING id",
        )
        .bind(&Uuid::new_v4().simple().to_string()[..16])
        .bind(role)
        .fetch_one(db)
        .await
        .unwrap()
    }
    async fn insert_plant(db: &PgPool, owner: Uuid) -> Uuid {
        sqlx::query_scalar(
            "INSERT INTO rmc_plants(owner_id,name,code,latitude,longitude,address_line,city,state,pincode,contact_phone) \
             VALUES($1,'Collection Plant',$2,0,0,'Test','Test','Test','0','0') RETURNING id",
        )
        .bind(owner)
        .bind(Uuid::new_v4().simple().to_string())
        .fetch_one(db)
        .await
        .unwrap()
    }

    let owner = insert_user(&db, "owner").await;
    let admin_id = insert_user(&db, "central_admin").await;
    let staff = insert_user(&db, "accountant").await;
    let driver = insert_user(&db, "driver").await;
    let customer = insert_user(&db, "customer").await;
    let plant = insert_plant(&db, owner).await;
    let other_plant = insert_plant(&db, owner).await;
    sqlx::query("INSERT INTO plant_listing_requests(name,address,lat,lng,status,plant_id) VALUES('CI','CI',19,73,'APPROVED',$1)")
        .bind(plant)
        .execute(&db)
        .await
        .unwrap();
    for id in [owner, staff, admin_id] {
        sqlx::query("INSERT INTO user_totp_credentials(user_id,secret_key,is_enabled) VALUES($1,'fixture-only',TRUE)")
            .bind(id)
            .execute(&db)
            .await
            .unwrap();
    }
    sqlx::query("UPDATE users SET work_email_verified_at=clock_timestamp() WHERE id=$1")
        .bind(staff)
        .execute(&db)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO plant_staff(plant_id,user_id,role,is_active) VALUES($1,$2,'accountant',TRUE)",
    )
    .bind(plant)
    .bind(staff)
    .execute(&db)
    .await
    .unwrap();
    let permissions = vec![
        "plant.view".to_string(),
        "user.view".to_string(),
        "plant_owners.manage".to_string(),
    ];
    let token_hash = "b".repeat(64);
    sqlx::query(
        "INSERT INTO control_center_access(user_id,approved,permissions) VALUES($1,TRUE,$2)",
    )
    .bind(admin_id)
    .bind(&permissions)
    .execute(&db)
    .await
    .unwrap();
    sqlx::query("INSERT INTO control_center_sessions(user_id,token_hash,expires_at) VALUES($1,$2,NOW()+INTERVAL '1 hour')")
        .bind(admin_id).bind(&token_hash).execute(&db).await.unwrap();
    sqlx::query("INSERT INTO control_center_step_ups(user_id,token_hash,expires_at) VALUES($1,$2,NOW()+INTERVAL '5 minutes')")
        .bind(admin_id).bind(&token_hash).execute(&db).await.unwrap();

    let mat_id: Uuid = sqlx::query_scalar(
        "INSERT INTO plant_materials(plant_id,name,material_type,unit,current_stock,minimum_stock) VALUES($1,'OPC 53','CEMENT','bags',100,20) RETURNING id",
    )
    .bind(plant)
    .fetch_one(&db)
    .await
    .unwrap();
    let other_mat: Uuid = sqlx::query_scalar(
        "INSERT INTO plant_materials(plant_id,name,material_type,unit,current_stock,minimum_stock) VALUES($1,'OPC 43','CEMENT','bags',50,10) RETURNING id",
    )
    .bind(other_plant)
    .fetch_one(&db)
    .await
    .unwrap();
    let idle_tm: Uuid = sqlx::query_scalar(
        "INSERT INTO transit_mixers(plant_id,registration_number,capacity_m3,driver_id,status) VALUES($1,'MH01AA1001',8,$2,'idle') RETURNING id",
    )
    .bind(plant)
    .bind(driver)
    .fetch_one(&db)
    .await
    .unwrap();
    let active_tm: Uuid = sqlx::query_scalar(
        "INSERT INTO transit_mixers(plant_id,registration_number,capacity_m3,driver_id,status) VALUES($1,'MH01AA1002',8,$2,'idle') RETURNING id",
    )
    .bind(plant)
    .bind(driver)
    .fetch_one(&db)
    .await
    .unwrap();
    let site: Uuid = sqlx::query_scalar(
        "INSERT INTO customer_sites(customer_id,name,address_line,city,state,pincode,latitude,longitude,contact_person,contact_phone) VALUES($1,'Site A','Line 1','Mumbai','MH','400001',19.0,72.8,'Cust','9876543210') RETURNING id",
    )
    .bind(customer)
    .fetch_one(&db)
    .await
    .unwrap();
    let order: Uuid = sqlx::query_scalar(
        "INSERT INTO orders(order_number,customer_id,plant_id,site_id,concrete_grade,total_quantity_m3,delivery_date,delivery_time_slot,total_amount,status,kyc_guard_required) VALUES('ORD-AD-1',$1,$2,$3,'M25',6,CURRENT_DATE,'AM',1,'produced',FALSE) RETURNING id",
    )
    .bind(customer)
    .bind(plant)
    .bind(site)
    .fetch_one(&db)
    .await
    .unwrap();
    let load: Uuid = sqlx::query_scalar(
        "INSERT INTO order_loads(order_id,load_number,quantity_m3,mixer_id,driver_id,status) VALUES($1,1,6,$2,$3,'ready_to_dispatch') RETURNING id",
    )
    .bind(order)
    .bind(active_tm)
    .bind(driver)
    .fetch_one(&db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO challans(load_id,challan_number,plant_code,customer_name,site_address,concrete_grade,quantity_m3,mixer_number,driver_name) VALUES($1,'CH-AD-1','P1','Cust','Site','M25',6,'MH01AA1002','Driver')",
    )
    .bind(load)
    .execute(&db)
    .await
    .unwrap();
    sqlx::query("INSERT INTO gate_passes(load_id,pass_number) VALUES($1,'GP-AD-1')")
        .bind(load)
        .execute(&db)
        .await
        .unwrap();

    let assignments = serde_json::json!([{
        "staff_user_id": staff,
        "label": "Operations Combo",
        "planned_email": "",
        "modules": ["material_inventory", "fleet_availability", "dispatch_queue"],
        "actions": ["inventory.adjust", "fleet.status", "dispatch.advance"],
        "operational_roles": ["store_manager", "fleet_manager", "dispatcher"],
        "default_operational_role": "store_manager"
    }]);
    sqlx::query("INSERT INTO plant_staff_workspace_drafts(plant_id,version,requested_mode,assignments,updated_by) VALUES($1,1,'MULTI_ROLE',$2,$3)")
        .bind(plant).bind(assignments).bind(admin_id).execute(&db).await.unwrap();

    let app = state(db.clone());
    let bearer = |token: &str| {
        let mut headers = HeaderMap::new();
        headers.insert(AUTHORIZATION, format!("Bearer {token}").parse().unwrap());
        headers
    };
    let admin = WebAdmin {
        user: user(admin_id, "central_admin"),
        permissions,
        token_hash,
    };
    let owner_session = refresh::issue_after_auth(&app, owner, "owner", "", None, 1)
        .await
        .unwrap();
    let _ = adaptive::owner_decision(
        State(app.clone()),
        user(owner, "owner"),
        Path(plant),
        bearer(&owner_session.token),
        Json(serde_json::from_value(serde_json::json!({"version":1,"approve":true,"reason":"Approve operational combo workspace"})).unwrap()),
    )
    .await
    .unwrap();
    let Json(activation) = adaptive::set_activation(
        State(app.clone()),
        admin,
        Path(plant),
        Json(serde_json::from_value(serde_json::json!({"version":1,"reason":"Activate approved operational combo","owner_authorized":true,"enabled":true})).unwrap()),
    )
    .await
    .unwrap();
    assert_eq!(activation["effective_mode"], "MULTI_ROLE_ACTIONS");

    let issued = refresh::issue_after_auth(&app, staff, "accountant", "", None, 1)
        .await
        .unwrap();
    let headers = bearer(&issued.token);
    let _ = header_session_jti(&headers, &app.config.jwt_secret, staff).unwrap();

    // Default role is store_manager: inventory adjustment allowed, fleet & dispatch denied.
    let inv_collection = staff_collections::get_adaptive_collection(
        State(app.clone()),
        user(staff, "accountant"),
        Path("inventory".into()),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(
        inv_collection["items"][0]["actions"][0]["key"],
        "restock-material"
    );

    assert!(matches!(
        staff_routes::adjust_adaptive_inventory(
            State(app.clone()),
            user(staff, "accountant"),
            Path(mat_id),
            headers.clone(),
            Json(AdaptiveInventoryAdjustPayload {
                delta: Some(-5.0),
                quantity_change: None,
                amount: None,
                note: Some("Negative deduction must be rejected".into()),
                reason: None,
            }),
        )
        .await,
        Err(AppError::BadRequest(_))
    ));
    assert!(matches!(
        staff_routes::adjust_adaptive_inventory(
            State(app.clone()),
            user(staff, "accountant"),
            Path(other_mat),
            headers.clone(),
            Json(AdaptiveInventoryAdjustPayload {
                delta: Some(15.0),
                quantity_change: None,
                amount: None,
                note: Some("Cross-plant inventory must fail".into()),
                reason: None,
            }),
        )
        .await,
        Err(AppError::Forbidden(_))
    ));
    staff_routes::adjust_adaptive_inventory(
        State(app.clone()),
        user(staff, "accountant"),
        Path(mat_id),
        headers.clone(),
        Json(AdaptiveInventoryAdjustPayload {
            delta: Some(25.0),
            quantity_change: None,
            amount: None,
            note: Some("Supplier challan delivery verified at plant".into()),
            reason: None,
        }),
    )
    .await
    .unwrap();
    let new_stock: i64 =
        sqlx::query_scalar("SELECT current_stock::bigint FROM plant_materials WHERE id=$1")
            .bind(mat_id)
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(new_stock, 125);
    assert!(matches!(
        staff_routes::update_adaptive_fleet_status(
            State(app.clone()),
            user(staff, "accountant"),
            Path(idle_tm),
            headers.clone(),
            Json(UpdateVehicleStatusPayload {
                status: "maintenance".into()
            }),
        )
        .await,
        Err(AppError::Forbidden(_))
    ));

    // Switch to fleet_manager: can toggle idle mixer, blocked if active load exists.
    let _ = adaptive::switch_operational_role(
        State(app.clone()),
        user(staff, "accountant"),
        headers.clone(),
        Json(
            serde_json::from_value(serde_json::json!({"version":1,"role":"fleet_manager"}))
                .unwrap(),
        ),
    )
    .await
    .unwrap();
    assert!(matches!(
        staff_routes::update_adaptive_fleet_status(
            State(app.clone()),
            user(staff, "accountant"),
            Path(active_tm),
            headers.clone(),
            Json(UpdateVehicleStatusPayload {
                status: "maintenance".into()
            }),
        )
        .await,
        Err(AppError::Conflict(_))
    ));
    staff_routes::update_adaptive_fleet_status(
        State(app.clone()),
        user(staff, "accountant"),
        Path(idle_tm),
        headers.clone(),
        Json(UpdateVehicleStatusPayload {
            status: "maintenance".into(),
        }),
    )
    .await
    .unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, String>("SELECT status FROM transit_mixers WHERE id=$1")
            .bind(idle_tm)
            .fetch_one(&db)
            .await
            .unwrap(),
        "maintenance"
    );

    // Switch to dispatcher: dispatches the ready order atomically.
    let _ = adaptive::switch_operational_role(
        State(app.clone()),
        user(staff, "accountant"),
        headers.clone(),
        Json(serde_json::from_value(serde_json::json!({"version":1,"role":"dispatcher"})).unwrap()),
    )
    .await
    .unwrap();
    let dispatch_collection = staff_collections::get_adaptive_collection(
        State(app.clone()),
        user(staff, "accountant"),
        Path("dispatch".into()),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(
        dispatch_collection["items"][0]["actions"][0]["key"],
        "dispatch-load"
    );
    staff_routes::dispatch_adaptive_order(
        State(app.clone()),
        user(staff, "accountant"),
        Path(order),
        headers.clone(),
    )
    .await
    .unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, String>("SELECT status FROM order_loads WHERE id=$1")
            .bind(load)
            .fetch_one(&db)
            .await
            .unwrap(),
        "dispatched"
    );

    // Changing explicit standard permissions triggers invalidation of the adaptive
    // workspace so neither role switching nor inventory mutations can bypass it.
    sqlx::query(
        "INSERT INTO plant_staff_module_permissions(plant_id,user_id,module_key,can_view,can_edit,can_create,can_export,can_approve,updated_by)
         VALUES($1,$2,'material_inventory',TRUE,FALSE,FALSE,FALSE,FALSE,$3)",
    )
    .bind(plant)
    .bind(staff)
    .bind(owner)
    .execute(&db)
    .await
    .unwrap();
    assert!(matches!(
        adaptive::switch_operational_role(
            State(app.clone()),
            user(staff, "accountant"),
            headers.clone(),
            Json(
                serde_json::from_value(serde_json::json!({"version":1,"role":"store_manager"}))
                    .unwrap(),
            ),
        )
        .await,
        Err(AppError::Forbidden(_))
    ));
    assert!(matches!(
        staff_routes::adjust_adaptive_inventory(
            State(app),
            user(staff, "accountant"),
            Path(mat_id),
            headers,
            Json(AdaptiveInventoryAdjustPayload {
                delta: Some(5.0),
                quantity_change: None,
                amount: None,
                note: Some("Denied after explicit can_edit revocation".into()),
                reason: None,
            }),
        )
        .await,
        Err(AppError::Forbidden(_))
    ));
    let dispatch_audited: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM audit_logs WHERE action='adaptive.dispatch.advance' AND resource_id=$1)",
    )
    .bind(load.to_string())
    .fetch_one(&db)
    .await
    .unwrap();
    assert!(dispatch_audited);
}
