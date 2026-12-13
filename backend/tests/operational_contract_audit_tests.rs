mod support;

use axum::{
    body::{to_bytes, Body},
    http::{Method, Request, StatusCode},
    Router,
};
use serde_json::{json, Value};
use sqlx::PgPool;
use tower::ServiceExt;
use trackmyrmc_backend::{
    auth::jwt::generate_token, config::AppConfig, routes::build_app_router, state::AppState,
};
use uuid::Uuid;

fn test_state(db: PgPool) -> AppState {
    AppState::new(
        db,
        AppConfig {
            database_url: String::new(),
            jwt_secret: "contract-audit-secret".repeat(6),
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
            otp_pepper: "contract-audit-pepper".repeat(4),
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

async fn seed_user(db: &PgPool, role: &str, name: &str) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO users(phone,hashed_password,full_name,role) VALUES($1,'unused',$2,$3) RETURNING id",
    )
    .bind(format!("91{}", &Uuid::new_v4().simple().to_string()[..10]))
    .bind(name)
    .bind(role)
    .fetch_one(db)
    .await
    .unwrap()
}

async fn seed_plant(db: &PgPool, owner_id: Uuid, code_prefix: &str) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO rmc_plants(owner_id,name,code,latitude,longitude,address_line,city,state,pincode,contact_phone) \
         VALUES($1,$2,$3,19.076,72.877,'MIDC Plot 1','Mumbai','MH','400001','9999999999') RETURNING id",
    )
    .bind(owner_id)
    .bind(format!("{code_prefix} Plant"))
    .bind(format!("{code_prefix}-{}", &Uuid::new_v4().simple().to_string()[..6]))
    .fetch_one(db)
    .await
    .unwrap()
}

async fn assign_staff(db: &PgPool, plant_id: Uuid, user_id: Uuid, role: &str) {
    sqlx::query(
        "INSERT INTO plant_staff(plant_id,user_id,role,is_active,employment_status) VALUES($1,$2,$3,TRUE,'ACTIVE')",
    )
    .bind(plant_id)
    .bind(user_id)
    .bind(role)
    .execute(db)
    .await
    .unwrap();
}

async fn call_api(
    app: &Router,
    method: Method,
    path: &str,
    token: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut req = Request::builder()
        .uri(path)
        .method(method)
        .header("Authorization", format!("Bearer {token}"));
    let body = match body {
        Some(payload) => {
            req = req.header("Content-Type", "application/json");
            Body::from(payload.to_string())
        }
        None => Body::empty(),
    };
    let response = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 200_000).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[sqlx::test]
async fn put_plant_profile_succeeds_writes_audit_log_and_blocks_removed_staff(db: PgPool) {
    let state = test_state(db.clone());
    let app = build_app_router(state.clone());
    let owner = seed_user(&db, "plant_owner", "Plant Owner").await;
    let accountant = seed_user(&db, "accountant", "Removed Accountant").await;
    let plant_id = seed_plant(&db, owner, "PROF").await;
    assign_staff(&db, plant_id, accountant, "accountant").await;
    support::approve_fixture_assignments(&db).await;

    let owner_token =
        generate_token(owner, "plant_owner", "", None, &state.config.jwt_secret, 1).unwrap();
    let acc_token = generate_token(
        accountant,
        "accountant",
        "",
        None,
        &state.config.jwt_secret,
        1,
    )
    .unwrap();

    // Validation: blank legal_name is rejected with 400.
    let (bad_status, _) = call_api(
        &app,
        Method::PUT,
        &format!("/api/master/plants/{plant_id}/profile"),
        &owner_token,
        Some(json!({ "legal_name": "   ", "billing_address": "MIDC Plot 1" })),
    )
    .await;
    assert_eq!(bad_status, StatusCode::BAD_REQUEST);

    // Valid PUT succeeds and persists both profile and audit_logs.
    let (status, res) = call_api(
        &app,
        Method::PUT,
        &format!("/api/master/plants/{plant_id}/profile"),
        &owner_token,
        Some(json!({
            "legal_name": "Acme Concrete Pvt Ltd",
            "billing_address": "Plot 12, Industrial Estate",
            "gstin": "27AABCA1234F1Z5"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "PUT profile failed: {res}");

    let (get_status, profile_res) = call_api(
        &app,
        Method::GET,
        &format!("/api/master/plants/{plant_id}/profile"),
        &owner_token,
        None,
    )
    .await;
    assert_eq!(get_status, StatusCode::OK);
    assert_eq!(
        profile_res["profile"]["legal_name"].as_str(),
        Some("Acme Concrete Pvt Ltd")
    );
    let audit_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM audit_logs WHERE action='plant_profile.update' AND resource_id=$1",
    )
    .bind(plant_id.to_string())
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(audit_count, 1);

    // Removed or suspended accountant cannot update plant profile even if previous token is presented.
    sqlx::query(
        "UPDATE plant_staff SET employment_status='SUSPENDED' WHERE plant_id=$1 AND user_id=$2",
    )
    .bind(plant_id)
    .bind(accountant)
    .execute(&db)
    .await
    .unwrap();
    let (susp_status, _) = call_api(
        &app,
        Method::PUT,
        &format!("/api/master/plants/{plant_id}/profile"),
        &acc_token,
        Some(json!({
            "legal_name": "Tampered Suspended",
            "billing_address": "Tampered"
        })),
    )
    .await;
    assert!(
        matches!(
            susp_status,
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
        ),
        "Expected 401 or 403 for suspended staff, got {susp_status}"
    );

    sqlx::query(
        "UPDATE plant_staff SET is_active=FALSE, removed_at=NOW(), employment_status='REMOVED' WHERE plant_id=$1 AND user_id=$2",
    )
    .bind(plant_id)
    .bind(accountant)
    .execute(&db)
    .await
    .unwrap();
    let (removed_status, _) = call_api(
        &app,
        Method::PUT,
        &format!("/api/master/plants/{plant_id}/profile"),
        &acc_token,
        Some(json!({
            "legal_name": "Tampered",
            "billing_address": "Tampered"
        })),
    )
    .await;
    assert!(
        matches!(
            removed_status,
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
        ),
        "Expected 401 or 403 for removed staff, got {removed_status}"
    );
}

#[sqlx::test]
async fn record_purchase_receipt_updates_material_stock_atomically_and_rolls_back_on_error(
    db: PgPool,
) {
    let state = test_state(db.clone());
    let app = build_app_router(state.clone());
    let owner_a = seed_user(&db, "owner", "Owner A").await;
    let owner_b = seed_user(&db, "owner", "Owner B").await;
    let plant_a = seed_plant(&db, owner_a, "PA").await;
    let plant_b = seed_plant(&db, owner_b, "PB").await;

    let supplier_a: Uuid = sqlx::query_scalar(
        "INSERT INTO plant_suppliers(plant_id,name) VALUES($1,'Ultra Cement Co') RETURNING id",
    )
    .bind(plant_a)
    .fetch_one(&db)
    .await
    .unwrap();
    let mat_a: Uuid = sqlx::query_scalar(
        "INSERT INTO plant_materials(plant_id,name,material_type,unit,current_stock,minimum_stock) \
         VALUES($1,'OPC 53 Cement','cement','kg',1000,200) RETURNING id",
    )
    .bind(plant_a)
    .fetch_one(&db)
    .await
    .unwrap();
    let mat_b: Uuid = sqlx::query_scalar(
        "INSERT INTO plant_materials(plant_id,name,material_type,unit,current_stock,minimum_stock) \
         VALUES($1,'Foreign Material','cement','kg',500,50) RETURNING id",
    )
    .bind(plant_b)
    .fetch_one(&db)
    .await
    .unwrap();

    let owner_token =
        generate_token(owner_a, "owner", "", None, &state.config.jwt_secret, 1).unwrap();

    // Recording 2.5 MT into a kg-stocked material must add 2500 kg atomically + ledger + audit.
    let (status, body) = call_api(
        &app,
        Method::POST,
        &format!("/api/ops/plants/{plant_a}/purchases"),
        &owner_token,
        Some(json!({
            "supplier_id": supplier_a,
            "receipt_number": "GRN-001",
            "total_amount": 18500.12345,
            "lines": [
                { "material_id": mat_a, "quantity": 2.5, "unit": "MT" }
            ]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "Purchase receipt failed: {body}");
    let receipt_id = body["id"].as_str().unwrap();
    let recorded_total: bigdecimal::BigDecimal =
        sqlx::query_scalar("SELECT total_amount FROM purchase_receipts WHERE id=$1")
            .bind(Uuid::parse_str(receipt_id).unwrap())
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(
        recorded_total,
        "18500.12".parse::<bigdecimal::BigDecimal>().unwrap()
    );

    let stock_after: bigdecimal::BigDecimal =
        sqlx::query_scalar("SELECT current_stock FROM plant_materials WHERE id=$1")
            .bind(mat_a)
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(
        stock_after,
        "3500".parse::<bigdecimal::BigDecimal>().unwrap()
    );

    let adj_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM plant_material_adjustments WHERE material_id=$1 AND reason=$2",
    )
    .bind(mat_a)
    .bind(format!("PURCHASE_RECEIPT:{receipt_id}"))
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(adj_count, 1);

    let audit_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM audit_logs WHERE action='purchase.receipt.record' AND resource_id=$1",
    )
    .bind(receipt_id)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(audit_count, 1);

    // Receipt mixing valid plant_a material + foreign plant_b material must roll back cleanly.
    let (fail_status, _) = call_api(
        &app,
        Method::POST,
        &format!("/api/ops/plants/{plant_a}/purchases"),
        &owner_token,
        Some(json!({
            "supplier_id": supplier_a,
            "receipt_number": "GRN-002",
            "total_amount": 5000.0,
            "lines": [
                { "material_id": mat_a, "quantity": 100.0, "unit": "kg" },
                { "material_id": mat_b, "quantity": 50.0, "unit": "kg" }
            ]
        })),
    )
    .await;
    assert_eq!(fail_status, StatusCode::FORBIDDEN);

    let stock_unchanged: bigdecimal::BigDecimal =
        sqlx::query_scalar("SELECT current_stock FROM plant_materials WHERE id=$1")
            .bind(mat_a)
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(
        stock_unchanged,
        "3500".parse::<bigdecimal::BigDecimal>().unwrap()
    );
    let receipt_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM purchase_receipts WHERE plant_id=$1")
            .bind(plant_a)
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(receipt_count, 1);
}

#[sqlx::test]
async fn hr_routes_enforce_employee_master_grant_blocks_admin_edit_and_audits_owner_edit(
    db: PgPool,
) {
    let state = test_state(db.clone());
    let app = build_app_router(state.clone());
    let owner = seed_user(&db, "plant_owner", "Owner").await;
    let admin = seed_user(&db, "admin", "Plant Admin").await;
    let accountant = seed_user(&db, "accountant", "Accountant").await;
    let operator = seed_user(&db, "operator", "Batch Operator").await;
    let plant_id = seed_plant(&db, owner, "HR").await;

    assign_staff(&db, plant_id, admin, "admin").await;
    assign_staff(&db, plant_id, accountant, "accountant").await;
    assign_staff(&db, plant_id, operator, "operator").await;
    support::approve_fixture_assignments(&db).await;

    // Revoke accountant's payroll grant while keeping employee_master view enabled.
    sqlx::query(
        "UPDATE plant_staff_module_permissions SET can_view=FALSE, can_edit=FALSE, can_create=FALSE, can_export=FALSE, can_approve=FALSE WHERE plant_id=$1 AND user_id=$2 AND module_key='payroll'",
    )
    .bind(plant_id)
    .bind(accountant)
    .execute(&db)
    .await
    .unwrap();

    let owner_token =
        generate_token(owner, "plant_owner", "", None, &state.config.jwt_secret, 1).unwrap();
    let admin_token =
        generate_token(admin, "admin", "", None, &state.config.jwt_secret, 1).unwrap();
    let acc_token = generate_token(
        accountant,
        "accountant",
        "",
        None,
        &state.config.jwt_secret,
        1,
    )
    .unwrap();

    // Accountant can read /api/hr/employees under employee_master even when payroll is revoked.
    let (acc_status, _) = call_api(&app, Method::GET, "/api/hr/employees", &acc_token, None).await;
    assert_eq!(acc_status, StatusCode::OK);

    // Plant Admin can read /api/hr/employees, sees can_edit=false, and is blocked from mutating HR/salary.
    let (admin_read, admin_body) =
        call_api(&app, Method::GET, "/api/hr/employees", &admin_token, None).await;
    assert_eq!(admin_read, StatusCode::OK);
    assert_eq!(admin_body["can_edit"], Value::Bool(false));

    let (admin_prof_edit, _) = call_api(
        &app,
        Method::PUT,
        &format!("/api/hr/plants/{plant_id}/employees/{operator}/profile"),
        &admin_token,
        Some(json!({ "designation": "Lead" })),
    )
    .await;
    assert_eq!(admin_prof_edit, StatusCode::FORBIDDEN);

    let (admin_sal_edit, _) = call_api(
        &app,
        Method::PUT,
        &format!("/api/hr/plants/{plant_id}/employees/{operator}/salary"),
        &admin_token,
        Some(json!({ "basic_amount": 35000.0 })),
    )
    .await;
    assert_eq!(admin_sal_edit, StatusCode::FORBIDDEN);

    // Owner edit succeeds and records audit_logs.
    let (owner_prof, _) = call_api(
        &app,
        Method::PUT,
        &format!("/api/hr/plants/{plant_id}/employees/{operator}/profile"),
        &owner_token,
        Some(json!({ "designation": "Senior Batch Operator", "department": "Production" })),
    )
    .await;
    assert_eq!(owner_prof, StatusCode::OK);

    let (owner_sal, _) = call_api(
        &app,
        Method::PUT,
        &format!("/api/hr/plants/{plant_id}/employees/{operator}/salary"),
        &owner_token,
        Some(json!({ "basic_amount": 32000.0, "hra_amount": 4000.0 })),
    )
    .await;
    assert_eq!(owner_sal, StatusCode::OK);

    let hr_audits: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM audit_logs WHERE resource_id=$1 AND action IN ('hr.employee_profile.update','hr.salary_structure.update')",
    )
    .bind(operator.to_string())
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(hr_audits, 2);
}

#[sqlx::test]
async fn owner_routes_enforce_active_admin_assignment_and_module_permissions(db: PgPool) {
    let state = test_state(db.clone());
    let app = build_app_router(state.clone());
    let owner_a = seed_user(&db, "owner", "Owner A").await;
    let owner_b = seed_user(&db, "owner", "Owner B").await;
    let admin = seed_user(&db, "admin", "Plant Admin").await;
    let customer = seed_user(&db, "customer", "Site Buyer").await;

    let plant_a = seed_plant(&db, owner_a, "OWA").await;
    let plant_b = seed_plant(&db, owner_b, "OWB").await;
    assign_staff(&db, plant_a, admin, "admin").await;
    support::approve_fixture_assignments(&db).await;

    let site_id: Uuid = sqlx::query_scalar(
        "INSERT INTO customer_sites(customer_id,name,address_line,city,state,pincode,latitude,longitude,contact_person,contact_phone) \
         VALUES($1,'Site A','Plot A','Mumbai','MH','400001',19.076,72.877,'Buyer','9999999999') RETURNING id",
    )
    .bind(customer)
    .fetch_one(&db)
    .await
    .unwrap();
    let order_a: Uuid = sqlx::query_scalar(
        "INSERT INTO orders(order_number,customer_id,plant_id,site_id,concrete_grade,total_quantity_m3,delivery_date,delivery_time_slot,total_amount,status) \
         VALUES('ORD-ADM-A',$1,$2,$3,'M25',6,CURRENT_DATE,'10:00',30000,'pending') RETURNING id",
    )
    .bind(customer)
    .bind(plant_a)
    .bind(site_id)
    .fetch_one(&db)
    .await
    .unwrap();
    let _order_b: Uuid = sqlx::query_scalar(
        "INSERT INTO orders(order_number,customer_id,plant_id,site_id,concrete_grade,total_quantity_m3,delivery_date,delivery_time_slot,total_amount,status) \
         VALUES('ORD-ADM-B',$1,$2,$3,'M25',6,CURRENT_DATE,'10:00',30000,'pending') RETURNING id",
    )
    .bind(customer)
    .bind(plant_b)
    .bind(site_id)
    .fetch_one(&db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO transit_mixers(plant_id,registration_number,capacity_m3,status) VALUES($1,'MH01TM1111',6,'idle')",
    )
    .bind(plant_a)
    .execute(&db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO transit_mixers(plant_id,registration_number,capacity_m3,status) VALUES($1,'MH02TM2222',6,'idle')",
    )
    .bind(plant_b)
    .execute(&db)
    .await
    .unwrap();

    let admin_token =
        generate_token(admin, "admin", "", None, &state.config.jwt_secret, 1).unwrap();

    let (ord_status, ord_body) =
        call_api(&app, Method::GET, "/api/owner/orders", &admin_token, None).await;
    assert_eq!(ord_status, StatusCode::OK);
    let orders = ord_body["orders"].as_array().unwrap();
    assert_eq!(orders.len(), 1);
    assert_eq!(orders[0]["order_number"].as_str(), Some("ORD-ADM-A"));

    let (fleet_status, fleet_body) =
        call_api(&app, Method::GET, "/api/owner/fleet", &admin_token, None).await;
    assert_eq!(fleet_status, StatusCode::OK);
    assert_eq!(fleet_body["fleet"].as_array().unwrap().len(), 1);

    // Revoke dispatch_queue permission for admin.
    sqlx::query(
        "UPDATE plant_staff_module_permissions SET can_view=FALSE, can_edit=FALSE, can_create=FALSE, can_export=FALSE, can_approve=FALSE WHERE plant_id=$1 AND user_id=$2 AND module_key='dispatch_queue'",
    )
    .bind(plant_a)
    .bind(admin)
    .execute(&db)
    .await
    .unwrap();
    let (_, revoked_orders) =
        call_api(&app, Method::GET, "/api/owner/orders", &admin_token, None).await;
    assert_eq!(revoked_orders["orders"].as_array().unwrap().len(), 0);
    let (approve_denied, _) = call_api(
        &app,
        Method::POST,
        &format!("/api/owner/orders/{order_a}/approve"),
        &admin_token,
        None,
    )
    .await;
    assert_eq!(approve_denied, StatusCode::FORBIDDEN);

    // Suspending admin removes visibility across fleet and billing overview immediately.
    sqlx::query(
        "UPDATE plant_staff SET employment_status='SUSPENDED' WHERE plant_id=$1 AND user_id=$2",
    )
    .bind(plant_a)
    .bind(admin)
    .execute(&db)
    .await
    .unwrap();
    let (_, susp_fleet) = call_api(&app, Method::GET, "/api/owner/fleet", &admin_token, None).await;
    assert_eq!(susp_fleet["fleet"].as_array().unwrap().len(), 0);
    let (_, susp_billing) =
        call_api(&app, Method::GET, "/api/owner/billing", &admin_token, None).await;
    assert_eq!(susp_billing["active_mixers"].as_i64(), Some(0));
}

#[sqlx::test]
async fn challan_route_allows_staff_with_challan_gate_pass_and_blocks_others(db: PgPool) {
    let state = test_state(db.clone());
    let app = build_app_router(state.clone());
    let owner = seed_user(&db, "owner", "Owner").await;
    let dispatcher = seed_user(&db, "dispatcher", "Plant Dispatcher").await;
    let outsider = seed_user(&db, "dispatcher", "Foreign Dispatcher").await;
    let accountant = seed_user(&db, "accountant", "Plant Accountant").await;
    let customer = seed_user(&db, "customer", "Buyer").await;

    let plant_id = seed_plant(&db, owner, "CH").await;
    let other_plant = seed_plant(&db, owner, "CHX").await;
    assign_staff(&db, plant_id, dispatcher, "dispatcher").await;
    assign_staff(&db, other_plant, outsider, "dispatcher").await;
    assign_staff(&db, plant_id, accountant, "accountant").await;
    support::approve_fixture_assignments(&db).await;

    let site_id: Uuid = sqlx::query_scalar(
        "INSERT INTO customer_sites(customer_id,name,address_line,city,state,pincode,latitude,longitude,contact_person,contact_phone) \
         VALUES($1,'Challan Site','Site Rd','Pune','MH','411001',18.52,73.85,'Buyer','9999999999') RETURNING id",
    )
    .bind(customer)
    .fetch_one(&db)
    .await
    .unwrap();
    let order_id: Uuid = sqlx::query_scalar(
        "INSERT INTO orders(order_number,customer_id,plant_id,site_id,concrete_grade,total_quantity_m3,delivery_date,delivery_time_slot,total_amount,status) \
         VALUES('ORD-CH-1',$1,$2,$3,'M30',6,CURRENT_DATE,'11:00',36000,'dispatched') RETURNING id",
    )
    .bind(customer)
    .bind(plant_id)
    .bind(site_id)
    .fetch_one(&db)
    .await
    .unwrap();
    let load_id: Uuid = sqlx::query_scalar(
        "INSERT INTO order_loads(order_id,load_number,quantity_m3,status) VALUES($1,1,6,'ready_to_dispatch') RETURNING id",
    )
    .bind(order_id)
    .fetch_one(&db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO challans(load_id,challan_number,plant_code,customer_name,site_address,concrete_grade,quantity_m3,mixer_number,driver_name) \
         VALUES($1,'CH-001','CH','Buyer','Site Rd','M30',6,'MH12TM9999','Driver X')",
    )
    .bind(load_id)
    .execute(&db)
    .await
    .unwrap();

    let disp_token = generate_token(
        dispatcher,
        "dispatcher",
        "",
        None,
        &state.config.jwt_secret,
        1,
    )
    .unwrap();
    let outsider_token = generate_token(
        outsider,
        "dispatcher",
        "",
        None,
        &state.config.jwt_secret,
        1,
    )
    .unwrap();
    let acc_token = generate_token(
        accountant,
        "accountant",
        "",
        None,
        &state.config.jwt_secret,
        1,
    )
    .unwrap();

    let (ok_status, challan_body) = call_api(
        &app,
        Method::GET,
        &format!("/api/owner/orders/{order_id}/challan"),
        &disp_token,
        None,
    )
    .await;
    assert_eq!(
        ok_status,
        StatusCode::OK,
        "Dispatcher challan failed: {challan_body}"
    );
    assert_eq!(
        challan_body["challan"]["challan_number"].as_str(),
        Some("CH-001")
    );

    let (foreign_status, _) = call_api(
        &app,
        Method::GET,
        &format!("/api/owner/orders/{order_id}/challan"),
        &outsider_token,
        None,
    )
    .await;
    assert_eq!(foreign_status, StatusCode::FORBIDDEN);

    let (acc_status, _) = call_api(
        &app,
        Method::GET,
        &format!("/api/owner/orders/{order_id}/challan"),
        &acc_token,
        None,
    )
    .await;
    assert_eq!(acc_status, StatusCode::FORBIDDEN);
}

#[sqlx::test]
async fn industrial_insights_empty_owner_snapshot_and_cross_tenant_denial(db: PgPool) {
    let state = test_state(db.clone());
    let app = build_app_router(state.clone());
    let owner = seed_user(&db, "plant_owner", "Insights Owner").await;
    let other = seed_user(&db, "plant_owner", "Other Owner").await;
    let plant = seed_plant(&db, owner, "INSIGHT").await;
    let token =
        generate_token(owner, "plant_owner", "", None, &state.config.jwt_secret, 1).unwrap();
    let other_token =
        generate_token(other, "plant_owner", "", None, &state.config.jwt_secret, 1).unwrap();
    let path = format!("/api/owner/plants/{plant}/industrial-insights");
    let (status, value) = call_api(&app, Method::GET, &path, &token, None).await;
    assert_eq!(status, StatusCode::OK, "{value}");
    assert_eq!(value["demand"]["observed_order_days"], 0);
    assert!(value["demand"]["daily_observed_order_baseline_m3"].is_null());
    assert_eq!(value["maintenance"], json!([]));
    assert_eq!(value["passports"], json!([]));
    let foreign_plant = seed_plant(&db, other, "FOREIGN").await;
    for (id, plate, mixer_status) in [
        (plant, "MH01AI1234", "maintenance"),
        (foreign_plant, "MH02AI5678", "idle"),
    ] {
        sqlx::query(
            "INSERT INTO transit_mixers(plant_id,registration_number,capacity_m3,status) VALUES($1,$2,6,$3)",
        )
        .bind(id)
        .bind(plate)
        .bind(mixer_status)
        .execute(&db)
        .await
        .unwrap();
    }
    let (status, value) = call_api(&app, Method::GET, &path, &token, None).await;
    assert_eq!(status, StatusCode::OK);
    let maintenance = value["maintenance"].as_array().unwrap();
    assert_eq!(maintenance.len(), 1);
    assert_eq!(maintenance[0]["registration_number"], "MH01AI1234");
    assert_eq!(maintenance[0]["review_signal"], "CURRENTLY_IN_MAINTENANCE");
    let (status, _) = call_api(&app, Method::GET, &path, &other_token, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call_api(
        &app,
        Method::GET,
        "/api/control-center/investor-evidence",
        &token,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[sqlx::test]
async fn investor_evidence_query_executes_on_empty_database(db: PgPool) {
    let result: Value = sqlx::query_scalar(include_str!(
        "../src/routes/industrial_insights/funding.sql"
    ))
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(result["paid_plants"], 0);
    assert_eq!(result["subscription_orders"], 0);
    assert_eq!(result["subscription_gross_minor"], "0");
    assert_eq!(result["promotion_gross_minor"], "0");
    assert_eq!(result["known_cohort_refunds_minor"], "0");
    assert_eq!(result["unlinked_registration_minor"], "0");
    assert_eq!(result["production_batches"], 0);
}

#[sqlx::test]
async fn industrial_demand_retains_scheduled_and_in_production_orders(db: PgPool) {
    let owner = seed_user(&db, "plant_owner", "Demand Owner").await;
    let customer = seed_user(&db, "customer", "Demand Buyer").await;
    let plant = seed_plant(&db, owner, "DEMAND").await;
    let site: Uuid = sqlx::query_scalar(
        "INSERT INTO customer_sites(customer_id,name,address_line,city,state,pincode,latitude,longitude,contact_person,contact_phone)
         VALUES($1,'Demand Site','Plot A','Mumbai','MH','400001',19.076,72.877,'Buyer','9999999999') RETURNING id",
    )
    .bind(customer)
    .fetch_one(&db)
    .await
    .unwrap();
    for (number, status, days) in [
        ("DEMAND-A", "scheduled", 1_i32),
        ("DEMAND-B", "in_production", 2),
        ("DEMAND-C", "scheduled", -1),
        ("DEMAND-D", "in_production", -2),
        ("DEMAND-E", "cancelled", 1),
    ] {
        sqlx::query(
            "INSERT INTO orders(order_number,customer_id,plant_id,site_id,concrete_grade,total_quantity_m3,delivery_date,delivery_time_slot,total_amount,status)
             VALUES($1,$2,$3,$4,'M25',6,(statement_timestamp() AT TIME ZONE 'Asia/Kolkata')::date+$5,'10:00',30000,$6)",
        )
        .bind(number)
        .bind(customer)
        .bind(plant)
        .bind(site)
        .bind(days)
        .bind(status)
        .execute(&db)
        .await
        .unwrap();
    }
    let result: Value =
        sqlx::query_scalar(include_str!("../src/routes/industrial_insights/owner.sql"))
            .bind(plant)
            .bind(owner)
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(result["demand"]["observed_order_days"], 2);
    assert_eq!(result["demand"]["historical_order_m3"].as_f64(), Some(12.0));
    assert_eq!(
        result["demand"]["scheduled_order_m3_next_7_days"].as_f64(),
        Some(12.0)
    );
}

#[sqlx::test]
async fn investor_evidence_requires_approved_web_session_permissions_and_fresh_mfa(db: PgPool) {
    use sha2::{Digest, Sha256};

    let state = test_state(db.clone());
    let app = build_app_router(state.clone());
    let admin = seed_user(&db, "central_admin", "Evidence Admin").await;
    let token = generate_token(
        admin,
        "central_admin",
        "",
        None,
        &state.config.jwt_secret,
        1,
    )
    .unwrap();
    let hash = format!("{:x}", Sha256::digest(token.as_bytes()));
    let path = "/api/control-center/investor-evidence";

    sqlx::query("INSERT INTO control_center_access(user_id,approved,permissions) VALUES($1,TRUE,ARRAY['system.view','plant.view','payment.view'])")
        .bind(admin).execute(&db).await.unwrap();
    let (status, _) = call_api(&app, Method::GET, path, &token, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    sqlx::query("INSERT INTO control_center_sessions(user_id,token_hash,expires_at) VALUES($1,$2,NOW()+INTERVAL '1 hour')")
        .bind(admin).bind(&hash).execute(&db).await.unwrap();
    let (status, _) = call_api(&app, Method::GET, path, &token, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    sqlx::query("INSERT INTO control_center_step_ups(user_id,token_hash,expires_at) VALUES($1,$2,NOW()+INTERVAL '5 minutes')")
        .bind(admin).bind(&hash).execute(&db).await.unwrap();
    for permission in ["system.view", "plant.view", "payment.view"] {
        sqlx::query("UPDATE control_center_access SET permissions=array_remove(ARRAY['system.view','plant.view','payment.view'],$2) WHERE user_id=$1")
            .bind(admin).bind(permission).execute(&db).await.unwrap();
        let (status, _) = call_api(&app, Method::GET, path, &token, None).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "missing {permission}");
    }

    sqlx::query("UPDATE control_center_access SET permissions=ARRAY['system.view','plant.view','payment.view'] WHERE user_id=$1")
        .bind(admin).execute(&db).await.unwrap();
    let (status, body) = call_api(&app, Method::GET, path, &token, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["subscription_gross_minor"], "0");

    sqlx::query(
        "UPDATE control_center_step_ups SET expires_at=NOW()-INTERVAL '1 second' WHERE user_id=$1",
    )
    .bind(admin)
    .execute(&db)
    .await
    .unwrap();
    let (status, _) = call_api(&app, Method::GET, path, &token, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}
