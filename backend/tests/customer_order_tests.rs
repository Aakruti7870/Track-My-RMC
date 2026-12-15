mod support;
use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use bigdecimal::BigDecimal;
use serde_json::{json, Value};
use sqlx::PgPool;
use tower::ServiceExt;
use trackmyrmc_backend::{
    auth::jwt::generate_token, config::AppConfig, routes::build_app_router, state::AppState,
};
use uuid::Uuid;

fn state(db: PgPool) -> AppState {
    AppState::new(
        db,
        AppConfig {
            database_url: String::new(),
            jwt_secret: "isolated-orders".repeat(8),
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
            otp_pepper: "isolated-orders".repeat(5),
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

async fn identity(db: &PgPool, role: &str) -> Uuid {
    sqlx::query_scalar("INSERT INTO users(phone,hashed_password,full_name,role) VALUES($1,'unused','Customer',$2) RETURNING id")
        .bind(Uuid::new_v4().simple().to_string()[..18].to_string()).bind(role).fetch_one(db).await.unwrap()
}

async fn fixture(db: &PgPool) -> (AppState, Router, Uuid, Uuid, String) {
    let customer = identity(db, "customer").await;
    let owner = identity(db, "owner").await;
    sqlx::query("INSERT INTO user_profiles(user_id,kyc_status,verified_name) VALUES($1,'verified','Customer')").bind(customer).execute(db).await.unwrap();
    let plant:Uuid=sqlx::query_scalar("INSERT INTO rmc_plants(owner_id,name,code,latitude,longitude,address_line,city,state,pincode,contact_phone) VALUES($1,'Test','TEST',19,73,'Test','Test','Test','0','0') RETURNING id").bind(owner).fetch_one(db).await.unwrap();
    sqlx::query("INSERT INTO plant_listing_requests(name,address,lat,lng,status,plant_id) VALUES('Test','Test',19,73,'APPROVED',$1)").bind(plant).execute(db).await.unwrap();
    sqlx::query("INSERT INTO plant_rate_cards(plant_id,grade,rate_per_m3) VALUES($1,'M25',5000)")
        .bind(plant)
        .execute(db)
        .await
        .unwrap();
    let state = state(db.clone());
    let token =
        generate_token(customer, "customer", "", None, &state.config.jwt_secret, 1).unwrap();
    let app = build_app_router(state.clone());
    (state, app, customer, plant, token)
}

fn order(plant: Uuid, key: &str) -> Value {
    json!({"plant_id":plant,"site_id":null,"grade":"M25","quantity":6,"delivery_date":(chrono::Utc::now().date_naive()+chrono::Duration::days(1)).to_string(),"delivery_time":"10:00","site_name":"Site","site_address":"Manual address","lat":null,"lng":null,"contact_person":"Customer","contact_mobile":null,"notes":null,"quotation_id":null,"save_draft":false,"idempotency_key":key,"estimated_rate_per_m3":1})
}

async fn call(app: &Router, path: &str, body: Option<Value>, token: &str) -> (StatusCode, Value) {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(path)
                .method(if body.is_some() { "POST" } else { "GET" })
                .header("Authorization", format!("Bearer {token}"))
                .header("Content-Type", "application/json")
                .body(Body::from(body.map(|b| b.to_string()).unwrap_or_default()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 100000).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[sqlx::test]
async fn digilocker_name_case_changes_do_not_block_authority_approved_orders(db: PgPool) {
    let (_, app, customer, plant, token) = fixture(&db).await;
    sqlx::query("UPDATE user_profiles SET verified_name='CUSTOMER' WHERE user_id=$1")
        .bind(customer)
        .execute(&db)
        .await
        .unwrap();
    let (status, body) = call(
        &app,
        "/api/customer/orders",
        Some(order(plant, "digilocker-case-normalization")),
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "verified name case changed: {body}");
}

#[sqlx::test]
async fn digilocker_disabled_preserves_existing_kyc_and_never_starts_provider(db: PgPool) {
    let (_, app, customer, _, token) = fixture(&db).await;
    let (status, body) = call(&app, "/api/customer/kyc", None, &token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "VERIFIED");
    assert_eq!(body["provider"], "unavailable");

    // A disabled provider must remain inaccessible, including for a verified customer.
    let (status, _) = call(&app, "/api/customer/kyc/start", Some(json!({})), &token).await;
    assert_eq!(status, StatusCode::CONFLICT);

    sqlx::query(
        "UPDATE user_profiles SET kyc_status='unverified',verified_name=NULL WHERE user_id=$1",
    )
    .bind(customer)
    .execute(&db)
    .await
    .unwrap();
    let (status, body) = call(&app, "/api/customer/kyc", None, &token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "NOT_STARTED");

    let (status, _) = call(&app, "/api/customer/kyc", None, "invalid-token").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test]
async fn map_endpoints_never_fabricate_places_routes_or_provider_health(db: PgPool) {
    let (_, app, _, _, token) = fixture(&db).await;
    let (status, body) = call(&app, "/api/maps/status", None, &token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "unavailable");
    assert_eq!(body["google_places_configured"], false);
    for path in [
        "/api/maps/place/ChIJ_test",
        "/api/maps/autocomplete?input=Panvel",
        "/api/maps/route?origin_lat=19&origin_lng=73&dest_lat=19.1&dest_lng=73.1",
    ] {
        let (status, body) = call(&app, path, None, &token).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{path}");
        assert_eq!(body["success"], false);
        assert!(body.get("lat").is_none());
        assert!(body.get("polyline").is_none());
        assert!(body.get("predictions").is_none());
        let (status, _) = call(&app, path, None, "invalid-token").await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    for path in [
        "/api/maps/place/not%20a%20place",
        "/api/maps/autocomplete?input=x",
        "/api/maps/route?origin_lat=91&origin_lng=73&dest_lat=19&dest_lng=73",
    ] {
        let (status, _) = call(&app, path, None, &token).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}");
    }
}

#[sqlx::test]
async fn nearby_search_route_filters_radius_grade_and_enforces_authentication(db: PgPool) {
    let (_, app, _, plant, token) = fixture(&db).await;
    let search =
        json!({"lat":19.0,"lng":73.0,"radius_km":10,"grade":"M-25","verified":true,"page_size":1});
    let (status, body) = call(
        &app,
        "/api/customer/plants/search",
        Some(search.clone()),
        &token,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "the discovery endpoint must not return 404: {body}"
    );
    assert_eq!(body["plants"][0]["id"], plant.to_string());
    assert!(body["plants"][0]["distance_km"].as_f64().unwrap() < 0.01);
    assert_eq!(body["has_more"], false);
    let (status, _) = call(
        &app,
        "/api/customer/plants/search",
        Some(search.clone()),
        "",
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (_, body) = call(
        &app,
        "/api/customer/plants/search",
        Some(json!({"lat":0,"lng":0,"radius_km":1})),
        &token,
    )
    .await;
    assert_eq!(body["plants"], json!([]));
    let (status, _) = call(
        &app,
        "/api/customer/plants/search",
        Some(json!({"lat":91,"lng":73})),
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (_, body) = call(
        &app,
        "/api/customer/plants/search",
        Some(json!({"q":"Test","grade":"M99"})),
        &token,
    )
    .await;
    assert_eq!(body["plants"], json!([]));
}

#[sqlx::test]
async fn plant_contacts_follow_approval_on_list_and_search_endpoints(db: PgPool) {
    let (_, app, _, approved_id, token) = fixture(&db).await;
    sqlx::query("UPDATE rmc_plants SET contact_phone=$1,contact_email=$2 WHERE id=$3")
        .bind("+917498276543")
        .bind("approved@example.com")
        .bind(approved_id)
        .execute(&db)
        .await
        .unwrap();

    let owner = identity(&db, "owner").await;
    let unapproved_id: Uuid = sqlx::query_scalar(
        "INSERT INTO rmc_plants(owner_id,name,code,latitude,longitude,address_line,city,state,pincode,contact_phone,contact_email) VALUES($1,'Unapproved Directory Plant','UNAPPROVED-DIR',19.1,73.1,'Example address','Panvel','Maharashtra','410206',$2,$3) RETURNING id"
    )
    .bind(owner)
    .bind("+917498212345")
    .bind("unapproved@example.com")
    .fetch_one(&db)
    .await
    .unwrap();

    for (path, payload) in [
        ("/api/customer/plants", None),
        ("/api/customer/plants/search", Some(json!({"page_size":30}))),
    ] {
        let (status, body) = call(&app, path, payload, &token).await;
        assert_eq!(status, StatusCode::OK, "{path}: {body}");
        let plants = body["plants"].as_array().expect("plants array");
        let unapproved = plants
            .iter()
            .find(|plant| plant["id"] == json!(unapproved_id))
            .expect("unapproved listing");
        assert_eq!(unapproved["verified"], false, "{path}");
        assert!(
            unapproved["contact_phone"].is_null(),
            "{path}: raw phone leaked"
        );
        assert!(
            unapproved["contact_email"].is_null(),
            "{path}: unapproved email leaked"
        );
        assert_eq!(unapproved["contact_phone_masked"], "9174982*****", "{path}");
        assert!(
            !body.to_string().contains("12345"),
            "{path}: phone suffix leaked"
        );
        assert!(
            !body.to_string().contains("unapproved@example.com"),
            "{path}: email leaked"
        );

        let approved = plants
            .iter()
            .find(|plant| plant["id"] == json!(approved_id))
            .expect("approved listing");
        assert_eq!(approved["verified"], true, "{path}");
        assert_eq!(approved["contact_phone"], "+917498276543", "{path}");
    }
}

#[sqlx::test]
async fn customer_tracking_is_owned_and_does_not_leak_reused_mixer_positions(db: PgPool) {
    let (state, app, _, plant, token) = fixture(&db).await;
    let (status, created) = call(
        &app,
        "/api/customer/orders",
        Some(order(plant, "tracking-contract")),
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let order_id = Uuid::parse_str(created["id"].as_str().unwrap()).unwrap();
    let path = format!("/api/customer/orders/{order_id}/tracking");
    let foreign = identity(&db, "customer").await;
    let foreign_token =
        generate_token(foreign, "customer", "", None, &state.config.jwt_secret, 1).unwrap();
    assert_eq!(
        call(&app, &path, None, &foreign_token).await.0,
        StatusCode::FORBIDDEN
    );
    let driver = identity(&db, "driver").await;
    let mixer:Uuid=sqlx::query_scalar("INSERT INTO transit_mixers(plant_id,registration_number,driver_id,last_latitude,last_longitude,last_ping_at) VALUES($1,'TRACK-TEST',$2,55,66,NOW()) RETURNING id").bind(plant).bind(driver).fetch_one(&db).await.unwrap();
    let load:Uuid=sqlx::query_scalar("INSERT INTO order_loads(order_id,load_number,mixer_id,driver_id,quantity_m3,status,dispatched_at) VALUES($1,99,$2,$3,6,'en_route',NOW()) RETURNING id").bind(order_id).bind(mixer).bind(driver).fetch_one(&db).await.unwrap();
    let (status, body) = call(&app, &path, None, &token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["active"], true);
    assert!(body["destination"].is_object());
    assert_eq!(
        body["active_loads"][0]["location"],
        Value::Null,
        "mixer-global GPS must not leak into a load"
    );
    sqlx::query("INSERT INTO gps_telemetry(mixer_id,driver_id,load_id,latitude,longitude,recorded_at) VALUES($1,$2,$3,19.1,73.1,NOW()-INTERVAL '5 minutes')").bind(mixer).bind(driver).bind(load).execute(&db).await.unwrap();
    let (_, body) = call(&app, &path, None, &token).await;
    assert_eq!(body["active_loads"][0]["id"], load.to_string());
    assert_eq!(body["active_loads"][0]["location"]["lat"], 19.1);
    assert_eq!(body["active_loads"][0]["location"]["stale"], true);
    assert!(body["active_loads"][0]["milestones"]["dispatched_at"].is_string());
}

#[sqlx::test]
async fn mobile_order_contract_uses_server_prices_and_concurrent_retries_create_one_site(
    db: PgPool,
) {
    let (_, app, customer, plant, token) = fixture(&db).await;
    let payload = order(plant, "mobile-order-request-1");
    let (a, b) = tokio::join!(
        call(&app, "/api/customer/orders", Some(payload.clone()), &token),
        call(&app, "/api/customer/orders", Some(payload.clone()), &token)
    );
    assert_eq!(a.0, StatusCode::OK);
    assert_eq!(b.0, StatusCode::OK);
    assert_eq!(a.1["id"], b.1["id"]);
    let alerts: Vec<Vec<String>> = sqlx::query_scalar(
        "SELECT parameters FROM central_operational_alerts WHERE source='orders' AND category='order'",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0][1], "Test");
    assert_eq!(alerts[0][2], "M25");
    assert_eq!(alerts[0][3].parse::<f64>().unwrap(), 6.0);
    let money: (BigDecimal, BigDecimal) =
        sqlx::query_as("SELECT total_amount,tax_amount FROM orders WHERE customer_id=$1")
            .bind(customer)
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(money, (BigDecimal::from(35400), BigDecimal::from(5400)));
    let counts:(i64,i64)=sqlx::query_as("SELECT (SELECT COUNT(*) FROM orders WHERE customer_id=$1),(SELECT COUNT(*) FROM customer_sites WHERE customer_id=$1)").bind(customer).fetch_one(&db).await.unwrap();
    assert_eq!(counts, (1, 1));
    let coords: (Option<f64>, Option<f64>) =
        sqlx::query_as("SELECT latitude,longitude FROM customer_sites WHERE customer_id=$1")
            .bind(customer)
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(coords, (None, None));
    sqlx::query("UPDATE plant_rate_cards SET rate_per_m3=6000 WHERE plant_id=$1")
        .bind(plant)
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(
        call(&app, "/api/customer/orders", Some(payload.clone()), &token)
            .await
            .1["id"],
        a.1["id"]
    );
    let mut changed = payload;
    changed["quantity"] = json!(7);
    assert_eq!(
        call(&app, "/api/customer/orders", Some(changed), &token)
            .await
            .0,
        StatusCode::CONFLICT
    );
    let (status, detail) = call(
        &app,
        &format!("/api/customer/orders/{}", a.1["id"].as_str().unwrap()),
        None,
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detail["order"]["quantity"], 6.0);
    assert_eq!(detail["order"]["site_address"], "Manual address");
}

#[sqlx::test]
async fn central_alerts_cover_order_production_transit_and_completion(db: PgPool) {
    let (_, app, customer, plant, token) = fixture(&db).await;
    let payload = order(plant, "central-order-lifecycle");
    let (status, _) = call(&app, "/api/customer/orders", Some(payload), &token).await;
    assert_eq!(status, StatusCode::OK);
    for milestone in ["produced", "in_transit", "completed"] {
        sqlx::query("UPDATE orders SET status=$1 WHERE customer_id=$2")
            .bind(milestone)
            .bind(customer)
            .execute(&db)
            .await
            .unwrap();
        let queued: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM central_operational_alerts WHERE source='orders' AND category='update' AND event=$1",
        )
        .bind(format!("Order {}", milestone.to_uppercase()))
        .fetch_one(&db)
        .await
        .unwrap();
        assert_eq!(queued, 1, "Missing lifecycle alert for {milestone}");
    }
}

#[sqlx::test]
async fn orders_enforce_kyc_site_ownership_rate_validity_and_draft_boundary(db: PgPool) {
    let (state, app, customer, plant, token) = fixture(&db).await;
    let mut payload = order(plant, "mobile-order-boundaries");
    sqlx::query("UPDATE user_profiles SET kyc_status='unverified' WHERE user_id=$1")
        .bind(customer)
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(
        call(&app, "/api/customer/orders", Some(payload.clone()), &token)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    payload["save_draft"] = json!(true);
    let (status, draft) = call(&app, "/api/customer/orders", Some(payload.clone()), &token).await;
    assert_eq!(status, StatusCode::OK);
    let queued: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM central_operational_alerts")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(queued, 0, "Drafts must not create central alerts");
    let owner: Uuid = sqlx::query_scalar("SELECT owner_id FROM rmc_plants WHERE id=$1")
        .bind(plant)
        .fetch_one(&db)
        .await
        .unwrap();
    let owner_token =
        generate_token(owner, "owner", "", None, &state.config.jwt_secret, 1).unwrap();
    assert_eq!(
        call(
            &app,
            &format!(
                "/api/owner/orders/{}/approve",
                draft["id"].as_str().unwrap()
            ),
            Some(json!({})),
            &owner_token
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    let draft_id = draft["id"].as_str().unwrap();
    assert_eq!(
        call(
            &app,
            &format!("/api/loads/orders/{draft_id}"),
            Some(json!({"quantity_m3": 1})),
            &owner_token,
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        call(
            &app,
            "/api/dispatcher/loads/assign",
            Some(json!({"order_id":draft_id,"load_number":1,"mixer_id":Uuid::new_v4(),"driver_id":Uuid::new_v4(),"quantity_m3":1})),
            &owner_token,
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    sqlx::query("UPDATE user_profiles SET kyc_status='verified' WHERE user_id=$1")
        .bind(customer)
        .execute(&db)
        .await
        .unwrap();
    let foreign = identity(&db, "customer").await;
    let site:Uuid=sqlx::query_scalar("INSERT INTO customer_sites(customer_id,name,address_line,city,state,pincode,contact_person,contact_phone) VALUES($1,'Foreign','Private','','','','','') RETURNING id").bind(foreign).fetch_one(&db).await.unwrap();
    payload["idempotency_key"] = json!("mobile-new-order-boundaries");
    payload["save_draft"] = json!(false);
    payload["site_id"] = json!(site);
    assert_eq!(
        call(
            &app,
            "/api/customer/quotation-requests",
            Some(json!({"plant_id":plant,"site_id":site,"grade":"M25","quantity":6})),
            &token
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(&app, "/api/customer/orders", Some(payload.clone()), &token)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    payload["site_id"] = Value::Null;
    sqlx::query("UPDATE plant_rate_cards SET effective_from=CURRENT_DATE+1 WHERE plant_id=$1")
        .bind(plant)
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(
        call(&app, "/api/customer/orders", Some(payload.clone()), &token)
            .await
            .0,
        StatusCode::CONFLICT
    );
    payload["quantity"] = json!(-1);
    assert_eq!(
        call(&app, "/api/customer/orders", Some(payload), &token)
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM orders WHERE plant_id=$1")
            .bind(plant)
            .fetch_one(&db)
            .await
            .unwrap(),
        1
    );
}

#[sqlx::test]
async fn accepted_quotation_is_consumed_once_with_immutable_financial_totals(db: PgPool) {
    let (_, app, customer, plant, token) = fixture(&db).await;
    let quote:Uuid=sqlx::query_scalar("INSERT INTO plant_quotations(plant_id,quotation_number,customer_id,customer_name,site_name,site_address,grade,quantity_m3,rate_per_m3,transport_amount,total_amount,valid_until,status) VALUES($1,'QT-TEST',$2,'Customer','Site','Address','M25',6,4500,100,31978,CURRENT_DATE+7,'SENT') RETURNING id").bind(plant).bind(customer).fetch_one(&db).await.unwrap();
    let (status, list) = call(&app, "/api/ops/customer/quotations", None, &token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list["quotations"][0]["total"], 31978.0);
    assert_eq!(list["quotations"][0]["quantity_m3"], 6.0);
    let decision = format!("/api/ops/customer/quotations/{quote}/decision");
    assert_eq!(
        call(&app, &decision, Some(json!({"action":"UNKNOWN"})), &token)
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        call(&app, &decision, Some(json!({"action":"ACCEPT"})), &token)
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        call(&app, &decision, Some(json!({"action":"ACCEPT"})), &token)
            .await
            .0,
        StatusCode::OK
    );
    let mut a = order(plant, "quotation-order-a");
    a["quotation_id"] = json!(quote);
    let mut b = a.clone();
    b["idempotency_key"] = json!("quotation-order-b");
    let (a, b) = tokio::join!(
        call(&app, "/api/customer/orders", Some(a), &token),
        call(&app, "/api/customer/orders", Some(b), &token)
    );
    assert!(
        (a.0 == StatusCode::OK && b.0 == StatusCode::CONFLICT)
            || (b.0 == StatusCode::OK && a.0 == StatusCode::CONFLICT)
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM orders WHERE quotation_id=$1")
            .bind(quote)
            .fetch_one(&db)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        sqlx::query_scalar::<_, String>("SELECT status FROM plant_quotations WHERE id=$1")
            .bind(quote)
            .fetch_one(&db)
            .await
            .unwrap(),
        "ORDER_CREATED"
    );
    let amounts: (BigDecimal, BigDecimal) =
        sqlx::query_as("SELECT total_amount,tax_amount FROM orders WHERE quotation_id=$1")
            .bind(quote)
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(amounts, (BigDecimal::from(31978), BigDecimal::from(4878)));
    assert_eq!(
        call(&app, &decision, Some(json!({"action":"DECLINE"})), &token)
            .await
            .0,
        StatusCode::CONFLICT
    );
}

#[sqlx::test]
async fn assistant_confirmation_requires_stored_customer_intent_and_reviewed_price(db: PgPool) {
    let (state, app, _, plant, token) = fixture(&db).await;
    let payload = order(plant, "assistant-request-test");
    assert_eq!(
        call(
            &app,
            "/api/assistant/orders/confirm",
            Some(json!({"intent_token":"forged","confirmed":true})),
            &token
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    let (status, intent) = call(
        &app,
        "/api/assistant/orders/prepare",
        Some(json!({"order":payload})),
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM orders WHERE plant_id=$1")
            .bind(plant)
            .fetch_one(&db)
            .await
            .unwrap(),
        0
    );
    let foreign = identity(&db, "customer").await;
    let foreign_token =
        generate_token(foreign, "customer", "", None, &state.config.jwt_secret, 1).unwrap();
    let confirm = json!({"intent_token":intent["intent_token"],"confirmed":true});
    assert_eq!(
        call(
            &app,
            "/api/assistant/orders/confirm",
            Some(confirm.clone()),
            &foreign_token
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    sqlx::query("UPDATE plant_rate_cards SET rate_per_m3=5500 WHERE plant_id=$1")
        .bind(plant)
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(
        call(
            &app,
            "/api/assistant/orders/confirm",
            Some(confirm.clone()),
            &token
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    sqlx::query("UPDATE plant_rate_cards SET rate_per_m3=5000 WHERE plant_id=$1")
        .bind(plant)
        .execute(&db)
        .await
        .unwrap();
    let (a, b) = tokio::join!(
        call(
            &app,
            "/api/assistant/orders/confirm",
            Some(confirm.clone()),
            &token
        ),
        call(&app, "/api/assistant/orders/confirm", Some(confirm), &token)
    );
    assert_eq!(a.0, StatusCode::OK);
    assert_eq!(b.0, StatusCode::OK);
    assert_eq!(a.1["id"], b.1["id"]);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM orders WHERE plant_id=$1")
            .bind(plant)
            .fetch_one(&db)
            .await
            .unwrap(),
        1
    );
}

#[sqlx::test]
async fn automation_missing_credentials_expired_leases_and_unconfigured_delivery_fail_closed(
    db: PgPool,
) {
    let (mut state, app, _, plant, token) = fixture(&db).await;
    let (_, created) = call(
        &app,
        "/api/customer/orders",
        Some(order(plant, "automation-order-test")),
        &token,
    )
    .await;
    let order: Uuid = created["id"].as_str().unwrap().parse().unwrap();
    let lease = Uuid::new_v4().to_string();
    let event:Uuid=sqlx::query_scalar("INSERT INTO order_automation_events(order_id,status,routing_key,worker_id,lease_token,lease_expires_at) VALUES($1,'PROCESSING','order.test','worker',$2,NOW()-INTERVAL '1 minute') RETURNING id").bind(order).bind(&lease).fetch_one(&db).await.unwrap();
    state.automation_worker_token = None;
    state.automation_callback_token = None;
    let app = build_app_router(state.clone());
    assert_eq!(
        call(
            &app,
            "/api/automation/worker-health",
            None,
            "test_automation_worker_secret_token_min_32_chars"
        )
        .await
        .0,
        StatusCode::INTERNAL_SERVER_ERROR
    );
    let worker = Uuid::new_v4().to_string();
    state.automation_worker_token = Some(worker.clone());
    let app = build_app_router(state);
    let payload = json!({"worker_id":"worker","lease_token":lease});
    assert_eq!(
        call(
            &app,
            &format!("/api/automation/events/{event}/ack"),
            Some(payload.clone()),
            &worker
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    sqlx::query("UPDATE order_automation_events SET lease_expires_at=NOW()+INTERVAL '5 minutes' WHERE id=$1").bind(event).execute(&db).await.unwrap();
    assert_eq!(
        call(
            &app,
            &format!("/api/automation/events/{event}/deliver"),
            Some(payload.clone()),
            &worker
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        sqlx::query_scalar::<_, String>("SELECT status FROM order_automation_events WHERE id=$1")
            .bind(event)
            .fetch_one(&db)
            .await
            .unwrap(),
        "PROCESSING"
    );
    assert_eq!(
        call(
            &app,
            &format!("/api/automation/events/{event}/ack"),
            Some(payload.clone()),
            &worker
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        call(
            &app,
            &format!("/api/automation/events/{event}/ack"),
            Some(payload),
            &worker
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
}

#[sqlx::test]
async fn generic_dispatcher_status_cannot_skip_production_and_pod(db: PgPool) {
    let (state, app, _, plant, token) = fixture(&db).await;
    let (_, created) = call(
        &app,
        "/api/customer/orders",
        Some(order(plant, "dispatcher-status-test")),
        &token,
    )
    .await;
    let id: Uuid = created["id"].as_str().unwrap().parse().unwrap();
    let dispatcher = identity(&db, "dispatcher").await;
    sqlx::query("INSERT INTO plant_staff(plant_id,user_id,role) VALUES($1,$2,'dispatcher')")
        .bind(plant)
        .bind(dispatcher)
        .execute(&db)
        .await
        .unwrap();
    support::approve_fixture_assignments(&db).await;
    sqlx::query("UPDATE orders SET status='scheduled' WHERE id=$1")
        .bind(id)
        .execute(&db)
        .await
        .unwrap();
    let token = generate_token(
        dispatcher,
        "dispatcher",
        "",
        None,
        &state.config.jwt_secret,
        1,
    )
    .unwrap();
    let response = app
        .oneshot(
            Request::builder()
                .uri(format!("/api/dispatcher/orders/{id}/status"))
                .method("PATCH")
                .header("Authorization", format!("Bearer {token}"))
                .header("Content-Type", "application/json")
                .body(Body::from(json!({"status":"dispatched"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert_eq!(
        sqlx::query_scalar::<_, String>("SELECT status FROM orders WHERE id=$1")
            .bind(id)
            .fetch_one(&db)
            .await
            .unwrap(),
        "scheduled"
    );
}

#[sqlx::test]
async fn cancellation_is_customer_scoped_atomic_and_idempotent(db: PgPool) {
    let (state, app, _, plant, token) = fixture(&db).await;
    let (_, created) = call(
        &app,
        "/api/customer/orders",
        Some(order(plant, "cancel-order-test")),
        &token,
    )
    .await;
    let id: Uuid = created["id"].as_str().unwrap().parse().unwrap();
    let path = format!("/api/customer/orders/{id}/cancel");
    let admin = identity(&db, "admin").await;
    let admin_token =
        generate_token(admin, "admin", "", None, &state.config.jwt_secret, 1).unwrap();
    assert_eq!(
        call(&app, &path, Some(json!({})), &admin_token).await.0,
        StatusCode::FORBIDDEN
    );
    let (a, b) = tokio::join!(
        call(&app, &path, Some(json!({})), &token),
        call(&app, &path, Some(json!({})), &token)
    );
    assert_eq!(a.0, StatusCode::OK);
    assert_eq!(b.0, StatusCode::OK);
    let changes: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM audit_logs WHERE resource_id=$1 AND action='order.cancel'",
    )
    .bind(id.to_string())
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(changes, 1);
    sqlx::query("UPDATE orders SET status='in_production' WHERE id=$1")
        .bind(id)
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(
        call(&app, &path, Some(json!({})), &token).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        sqlx::query_scalar::<_, String>("SELECT status FROM orders WHERE id=$1")
            .bind(id)
            .fetch_one(&db)
            .await
            .unwrap(),
        "in_production"
    );
}

#[sqlx::test]
async fn customer_rfq_owner_response_acceptance_and_order_use_exact_shared_contracts(db: PgPool) {
    let (state, app, _, plant, token) = fixture(&db).await;
    let payload = json!({"plant_id":plant,"grade":"M25","quantity":6,"site_name":"Customer site","site_address":"Address supplied by customer","pump_required":true});
    let (status, request) = call(
        &app,
        "/api/customer/quotation-requests",
        Some(payload),
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let id = request["id"].as_str().unwrap();
    let (status, requests) = call(&app, "/api/customer/quotation-requests", None, &token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(requests["requests"][0]["site_name"], "Customer site");
    assert_eq!(requests["requests"][0]["status"], "REQUESTED");
    assert_eq!(requests["requests"][0]["quantity"], 6.0);
    let owner: Uuid = sqlx::query_scalar("SELECT owner_id FROM rmc_plants WHERE id=$1")
        .bind(plant)
        .fetch_one(&db)
        .await
        .unwrap();
    let owner_token =
        generate_token(owner, "owner", "", None, &state.config.jwt_secret, 1).unwrap();
    let (_, me) = call(&app, "/api/me", None, &owner_token).await;
    assert_eq!(me["plant_id"], json!(plant));
    let (_, queue) = call(
        &app,
        &format!("/api/ops/plants/{plant}/quotation-requests"),
        None,
        &owner_token,
    )
    .await;
    assert_eq!(queue["requests"][0]["pump_required"], true);
    assert_eq!(queue["requests"][0]["status"], "REQUESTED");
    let path = format!("/api/ops/plants/{plant}/quotation-requests/{id}/respond");
    let response = json!({"action":"SEND","rate_per_m3":4500.01,"transport_amount":100.01,"pumping_amount":0.02,"gst_rate":18});
    let accountant = identity(&db, "accountant").await;
    sqlx::query("INSERT INTO plant_staff(plant_id,user_id,role) VALUES($1,$2,'accountant')")
        .bind(plant)
        .bind(accountant)
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO plant_staff_module_permissions(plant_id,user_id,module_key,can_view,can_edit,can_create,updated_by) VALUES($1,$2,'quotations',TRUE,TRUE,FALSE,$3)")
        .bind(plant).bind(accountant).bind(owner).execute(&db).await.unwrap();
    let accountant_token = generate_token(
        accountant,
        "accountant",
        "",
        None,
        &state.config.jwt_secret,
        1,
    )
    .unwrap();
    assert_eq!(
        call(&app, &path, Some(response.clone()), &accountant_token)
            .await
            .0,
        StatusCode::FORBIDDEN,
        "Edit must not create a quotation via RFQ SEND"
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM plant_quotations WHERE request_id=$1")
            .bind(id.parse::<Uuid>().unwrap())
            .fetch_one(&db)
            .await
            .unwrap(),
        0
    );
    let (_,decline_request)=call(&app,"/api/customer/quotation-requests",Some(json!({"plant_id":plant,"grade":"M25","quantity":4,"site_name":"Declined site","site_address":"Customer supplied address","pump_required":false})),&token).await;
    assert_eq!(
        call(
            &app,
            &format!(
                "/api/ops/plants/{plant}/quotation-requests/{}/respond",
                decline_request["id"].as_str().unwrap()
            ),
            Some(json!({"action":"DECLINE","decline_reason":"Plant has no capacity on requested day"})),
            &accountant_token
        )
        .await
        .0,
        StatusCode::OK,
        "Edit still permits a decline without issuing a quotation"
    );
    let foreign = identity(&db, "admin").await;
    let foreign_token =
        generate_token(foreign, "admin", "", None, &state.config.jwt_secret, 1).unwrap();
    assert_eq!(
        call(&app, &path, Some(response.clone()), &foreign_token)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    let (a, b) = tokio::join!(
        call(&app, &path, Some(response.clone()), &owner_token),
        call(&app, &path, Some(response.clone()), &owner_token)
    );
    assert_eq!(a.0, StatusCode::OK);
    assert_eq!(b.0, StatusCode::OK);
    assert_eq!(a.1["quotation"]["id"], b.1["quotation"]["id"]);
    let mut changed = response;
    changed["rate_per_m3"] = json!(4000);
    assert_eq!(
        call(&app, &path, Some(changed), &owner_token).await.0,
        StatusCode::CONFLICT
    );
    let (_, quotes) = call(&app, "/api/ops/customer/quotations", None, &token).await;
    assert_eq!(quotes["quotations"][0]["total"], 31978.11);
    let quote = quotes["quotations"][0]["id"].as_str().unwrap();
    assert_eq!(
        call(
            &app,
            &format!("/api/ops/customer/quotations/{quote}/decision"),
            Some(json!({"action":"ACCEPT"})),
            &token
        )
        .await
        .0,
        StatusCode::OK
    );
    let mut payload = order(plant, "rfq-linked-order-request");
    payload["quotation_id"] = json!(quote);
    payload["site_id"] = requests["requests"][0]["site_id"].clone();
    let mut draft = payload.clone();
    draft["save_draft"] = json!(true);
    draft["idempotency_key"] = json!("rfq-draft-does-not-consume");
    assert_eq!(
        call(&app, "/api/customer/orders", Some(draft), &token)
            .await
            .0,
        StatusCode::OK
    );
    let quote_status: String =
        sqlx::query_scalar("SELECT status FROM plant_quotations WHERE id=$1")
            .bind(quote.parse::<Uuid>().unwrap())
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(quote_status, "ACCEPTED");
    let (status, order) = call(&app, "/api/customer/orders", Some(payload), &token).await;
    assert_eq!(status, StatusCode::OK);
    let total: BigDecimal = sqlx::query_scalar("SELECT total_amount FROM orders WHERE id=$1")
        .bind(order["id"].as_str().unwrap().parse::<Uuid>().unwrap())
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(total, "31978.11".parse::<BigDecimal>().unwrap());
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM plant_quotations WHERE request_id=$1")
            .bind(id.parse::<Uuid>().unwrap())
            .fetch_one(&db)
            .await
            .unwrap(),
        1
    );
    let direct_path = format!("/api/ops/plants/{plant}/quotations");
    let direct = json!({"customer_name":"Customer","site_name":"Site","site_address":"Address","grade":"M25","quantity_m3":2,"rate_per_m3":987.65,"valid_until":(chrono::Utc::now().date_naive()+chrono::Duration::days(7)).to_string()});
    let mut invalid = direct.clone();
    invalid["rate_per_m3"] = json!(-1);
    assert_eq!(
        call(&app, &direct_path, Some(invalid), &owner_token)
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    let (a, b) = tokio::join!(
        call(&app, &direct_path, Some(direct.clone()), &owner_token),
        call(&app, &direct_path, Some(direct), &owner_token)
    );
    assert_eq!(a.0, StatusCode::OK);
    assert_eq!(b.0, StatusCode::OK);
    assert_ne!(a.1["quotation_number"], b.1["quotation_number"]);
    assert_eq!(a.1["total_amount"], 2330.85);
}

#[sqlx::test]
async fn saved_site_mobile_contract_serializes_default_and_preserves_linked_records(db: PgPool) {
    let (state, app, customer, plant, token) = fixture(&db).await;
    let body = json!({"name":"Site","address":"Customer supplied address","contact_person":null,"contact_mobile":null,"notes":"Gate 2","is_default":true});
    let (a, b) = tokio::join!(
        call(
            &app,
            "/api/master/customer/sites",
            Some(body.clone()),
            &token
        ),
        call(&app, "/api/master/customer/sites", Some(body), &token)
    );
    assert_eq!(a.0, StatusCode::OK);
    assert_eq!(b.0, StatusCode::OK);
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM customer_sites WHERE customer_id=$1 AND is_default"
        )
        .bind(customer)
        .fetch_one(&db)
        .await
        .unwrap(),
        1
    );
    let (status, sites) = call(&app, "/api/master/customer/sites", None, &token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(sites["sites"][0]["address"], "Customer supplied address");
    assert_eq!(sites["sites"][0]["notes"], "Gate 2");
    assert!(sites["sites"][0]["lat"].is_null());
    let id = a.1["id"].as_str().unwrap();
    let foreign = identity(&db, "customer").await;
    let foreign_token =
        generate_token(foreign, "customer", "", None, &state.config.jwt_secret, 1).unwrap();
    async fn remove(app: &Router, id: &str, token: &str) -> StatusCode {
        app.clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/api/master/customer/sites/{id}"))
                    .method("DELETE")
                    .header("Authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap()
            .status()
    }
    assert_eq!(
        remove(&app, id, &foreign_token).await,
        StatusCode::NOT_FOUND
    );
    let mut payload = order(plant, "saved-site-order-request");
    payload["site_id"] = json!(id);
    assert_eq!(
        call(&app, "/api/customer/orders", Some(payload), &token)
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(remove(&app, id, &token).await, StatusCode::CONFLICT);
    assert_eq!(
        remove(&app, b.1["id"].as_str().unwrap(), &token).await,
        StatusCode::OK
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM customer_sites WHERE customer_id=$1")
            .bind(customer)
            .fetch_one(&db)
            .await
            .unwrap(),
        1
    );
}

#[sqlx::test]
async fn customer_receiving_and_cube_follow_up_persist_observations_with_tenant_isolation(
    db: PgPool,
) {
    let (state, app, _, plant, token) = fixture(&db).await;
    let (_, order) = call(
        &app,
        "/api/customer/orders",
        Some(order(plant, "receiving-order-test")),
        &token,
    )
    .await;
    let cast = chrono::Utc::now().date_naive() - chrono::Duration::days(29);
    let payload = json!({"site_id":order["order"]["site_id"],"order_id":order["id"],"grade":"M25","received_quantity_m3":6,"arrival_time":"10:00","unloading_start_time":"10:10","unloading_end_time":"10:40","observed_slump_mm":120,"cube_sample_ids":["S-1"],"sample_cast_date":cast,"checklist":{"challan":true,"unknown":true},"notes":"Customer observation"});
    let foreign = identity(&db, "customer").await;
    let foreign_token =
        generate_token(foreign, "customer", "", None, &state.config.jwt_secret, 1).unwrap();
    assert_eq!(
        call(
            &app,
            "/api/customer/receiving-records",
            Some(payload.clone()),
            &foreign_token
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let mut invalid = payload.clone();
    invalid["grade"] = json!("M30");
    assert_eq!(
        call(
            &app,
            "/api/customer/receiving-records",
            Some(invalid),
            &token
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let mut invalid = payload.clone();
    invalid["unloading_start_time"] = json!("09:50");
    assert_eq!(
        call(
            &app,
            "/api/customer/receiving-records",
            Some(invalid),
            &token
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let mut invalid = payload.clone();
    invalid["cube_sample_ids"] = json!(["S-1", "s-1"]);
    assert_eq!(
        call(
            &app,
            "/api/customer/receiving-records",
            Some(invalid),
            &token
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let (status, record) = call(
        &app,
        "/api/customer/receiving-records",
        Some(payload),
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(record["record"]["received_quantity_m3"], 6.0);
    assert_eq!(record["record"]["record_type"], "CUSTOMER_OBSERVATION");
    assert_eq!(record["record"]["pending_cube_tests"], 2);
    assert_eq!(record["record"]["overdue_cube_tests"], 2);
    assert_eq!(record["record"]["unloading_end_time"], "10:40");
    assert!(record["record"]["checklist"].get("unknown").is_none());
    let id = record["id"].as_str().unwrap();
    async fn patch(app: &Router, path: &str, payload: Value, token: &str) -> (StatusCode, Value) {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(path)
                    .method("PATCH")
                    .header("Content-Type", "application/json")
                    .header("Authorization", format!("Bearer {token}"))
                    .body(Body::from(payload.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), 100000).await.unwrap();
        (status, serde_json::from_slice(&body).unwrap())
    }
    let path = format!("/api/customer/receiving-records/{id}/cube-results");
    let result = json!({"sample_id":"s-1","age_days":7,"tested_on":(cast+chrono::Duration::days(7)).to_string(),"result_mpa":31.5,"notes":"As reported by customer"});
    let admin = identity(&db, "admin").await;
    let admin_token =
        generate_token(admin, "admin", "", None, &state.config.jwt_secret, 1).unwrap();
    assert_eq!(
        patch(&app, &path, result.clone(), &admin_token).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        patch(&app, &path, result.clone(), &foreign_token).await.0,
        StatusCode::NOT_FOUND
    );
    let mut invalid = result.clone();
    invalid["sample_id"] = json!("unknown");
    assert_eq!(
        patch(&app, &path, invalid, &token).await.0,
        StatusCode::BAD_REQUEST
    );
    let (a, b) = tokio::join!(
        patch(&app, &path, result.clone(), &token),
        patch(&app, &path, result, &token)
    );
    assert_eq!(a.0, StatusCode::OK);
    assert_eq!(b.0, StatusCode::OK);
    assert_eq!(a.1["id"], b.1["id"]);
    assert_eq!(a.1["record"]["pending_cube_tests"], 1);
    assert_eq!(a.1["record"]["cube_test_results"][0]["result_mpa"], 31.5);
    assert!(a.1["record"]["cube_test_results"][0]["acceptance_status"].is_null());
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM cube_test_results WHERE record_id=$1")
            .bind(id.parse::<Uuid>().unwrap())
            .fetch_one(&db)
            .await
            .unwrap(),
        1
    );
    let second = json!({"sample_id":"S-1","age_days":28,"tested_on":chrono::Utc::now().date_naive().to_string(),"result_mpa":42});
    assert_eq!(
        patch(&app, &path, second, &token).await.1["record"]["pending_cube_tests"],
        0
    );
    let (_, rows) = call(
        &app,
        "/api/customer/receiving-records",
        None,
        &foreign_token,
    )
    .await;
    assert_eq!(rows["records"].as_array().unwrap().len(), 0);
    let (_, rows) = call(&app, "/api/customer/receiving-records", None, &token).await;
    assert_eq!(
        rows["records"][0]["cube_test_results"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[sqlx::test]
async fn pour_plan_returns_saved_load_schedule_without_allocating_real_trips(db: PgPool) {
    let (state, app, customer, _, token) = fixture(&db).await;
    let (_, site) = call(
        &app,
        "/api/master/customer/sites",
        Some(json!({"name":"Pour site","address":"Customer address"})),
        &token,
    )
    .await;
    let tomorrow = chrono::Utc::now().date_naive() + chrono::Duration::days(1);
    let payload = json!({"site_id":site["id"],"grade":"M25","total_quantity_m3":13,"mixer_capacity_m3":6,"pour_date":tomorrow,"start_time":"23:30","unload_minutes":30,"discharge_mode":"PUMP"});
    let foreign = identity(&db, "customer").await;
    let foreign_token =
        generate_token(foreign, "customer", "", None, &state.config.jwt_secret, 1).unwrap();
    assert_eq!(
        call(
            &app,
            "/api/customer/pour-plans",
            Some(payload.clone()),
            &foreign_token
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let mut invalid = payload.clone();
    invalid["mixer_capacity_m3"] = json!(0.01);
    invalid["total_quantity_m3"] = json!(10000);
    assert_eq!(
        call(&app, "/api/customer/pour-plans", Some(invalid), &token)
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    let (status, created) = call(&app, "/api/customer/pour-plans", Some(payload), &token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(created["plan"]["loads_count"], 3);
    assert_eq!(created["plan"]["loads"][2]["quantity_m3"], 1.0);
    assert_eq!(created["plan"]["loads"][1]["suggested_arrival"], "00:00");
    assert_eq!(created["plan"]["estimated_end_time"], "01:00");
    assert_eq!(
        created["plan"]["estimated_end_date"],
        json!(tomorrow + chrono::Duration::days(1))
    );
    let (_, plans) = call(&app, "/api/customer/pour-plans", None, &token).await;
    assert_eq!(plans["plans"][0]["loads"], created["plan"]["loads"]);
    assert_eq!(plans["plans"][0]["site_address"], "Customer address");
    let (_, plans) = call(&app, "/api/customer/pour-plans", None, &foreign_token).await;
    assert!(plans["plans"].as_array().unwrap().is_empty());
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT COUNT(*) FROM order_loads WHERE order_id IN(SELECT id FROM orders WHERE customer_id=$1)").bind(customer).fetch_one(&db).await.unwrap(),0);
}

#[sqlx::test]
async fn project_hub_aggregates_owned_records_without_multiplying_counts_or_guessing_delivery(
    db: PgPool,
) {
    let (state, app, customer, plant, token) = fixture(&db).await;
    let (_, first) = call(
        &app,
        "/api/customer/orders",
        Some(order(plant, "hub-first")),
        &token,
    )
    .await;
    let site = first["order"]["site_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let mut payload = order(plant, "hub-delivered");
    payload["site_id"] = json!(site);
    let (_, delivered) = call(&app, "/api/customer/orders", Some(payload.clone()), &token).await;
    let delivered_id = delivered["id"].as_str().unwrap().parse::<Uuid>().unwrap();
    sqlx::query("UPDATE orders SET status='delivered' WHERE id=$1")
        .bind(delivered_id)
        .execute(&db)
        .await
        .unwrap();
    let load:Uuid=sqlx::query_scalar("INSERT INTO order_loads(order_id,load_number,quantity_m3,status) VALUES($1,1,6,'delivered') RETURNING id").bind(delivered_id).fetch_one(&db).await.unwrap();
    sqlx::query("INSERT INTO proof_of_deliveries(load_id,receiver_name,receiver_phone,delivered_quantity) VALUES($1,'Synthetic receiver','0',5.5)").bind(load).execute(&db).await.unwrap();
    payload["idempotency_key"] = json!("hub-draft");
    payload["save_draft"] = json!(true);
    assert_eq!(
        call(&app, "/api/customer/orders", Some(payload), &token)
            .await
            .0,
        StatusCode::OK
    );
    let cast = chrono::Utc::now().date_naive() - chrono::Duration::days(29);
    let (_, receiving) = call(&app,"/api/customer/receiving-records",Some(json!({"site_id":site,"grade":"M25","received_quantity_m3":5.5,"sample_cast_date":cast,"cube_sample_ids":["A","B"]})),&token).await;
    let record = receiving["id"].as_str().unwrap().parse::<Uuid>().unwrap();
    sqlx::query("INSERT INTO cube_test_results(record_id,sample_id,age_days,tested_on,result_mpa) VALUES($1,'a',7,CURRENT_DATE,30)").bind(record).execute(&db).await.unwrap();
    assert_eq!(
        call(
            &app,
            "/api/customer/receiving-records",
            Some(json!({"site_id":site,"grade":"M25","received_quantity_m3":1})),
            &token
        )
        .await
        .0,
        StatusCode::OK
    );
    sqlx::query("INSERT INTO customer_pour_plans(customer_id,site_id,grade,total_quantity_m3,pour_date,start_time) VALUES($1,$2,'M25',6,CURRENT_DATE,'10:00')").bind(customer).bind(site).execute(&db).await.unwrap();
    let request:Uuid=sqlx::query_scalar("INSERT INTO customer_quotation_requests(customer_id,plant_id,site_id,grade,quantity_m3,required_date) VALUES($1,$2,$3,'M25',2,CURRENT_DATE) RETURNING id").bind(customer).bind(plant).bind(site).fetch_one(&db).await.unwrap();
    for (number, req, expiry) in [
        ("HUB-LINKED", Some(request), 1),
        ("HUB-LEGACY", None, 1),
        ("HUB-EXPIRED", None, -1),
    ] {
        sqlx::query("INSERT INTO plant_quotations(plant_id,quotation_number,request_id,customer_id,customer_name,site_name,site_address,grade,quantity_m3,rate_per_m3,total_amount,valid_until) VALUES($1,$2,$3,$4,'Customer','  SITE  ','  Manual   address  ','M25',2,5000,11800,CURRENT_DATE+$5::int)").bind(plant).bind(number).bind(req).bind(customer).bind(expiry).execute(&db).await.unwrap();
    }
    // A foreign customer's malformed historical link must not enter any aggregate.
    let foreign = identity(&db, "customer").await;
    let foreign_token =
        generate_token(foreign, "customer", "", None, &state.config.jwt_secret, 1).unwrap();
    sqlx::query("INSERT INTO customer_pour_plans(customer_id,site_id,grade,total_quantity_m3,pour_date,start_time) VALUES($1,$2,'M25',999,CURRENT_DATE,'10:00')").bind(foreign).bind(site).execute(&db).await.unwrap();
    let (status, hub) = call(&app, "/api/customer/project-sites", None, &token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(hub["count"], 1);
    let summary = &hub["sites"][0];
    assert_eq!(summary["orders_count"], 3);
    assert_eq!(summary["active_orders"], 1);
    assert_eq!(summary["delivered_orders"], 1);
    assert_eq!(summary["ordered_m3"], 18.0);
    assert_eq!(summary["delivered_m3"], 5.5);
    assert_eq!(summary["delivery_quantity_source"], "RECORDED_POD");
    assert_eq!(summary["pour_plans"], 1);
    assert_eq!(summary["receiving_records"], 2);
    assert_eq!(summary["pending_cube_tests"], 3);
    assert_eq!(summary["overdue_cube_tests"], 3);
    assert_eq!(summary["quotation_requests"], 1);
    assert_eq!(summary["official_quotations"], 3);
    assert_eq!(summary["open_quotations"], 2);
    assert_eq!(summary["upcoming_delivery"]["order_id"], first["id"]);
    assert_eq!(summary["upcoming_delivery"]["quantity"], 6.0);
    assert_eq!(
        call(&app, "/api/customer/project-sites", None, &foreign_token)
            .await
            .1["count"],
        0
    );
    let admin = identity(&db, "admin").await;
    let admin_token =
        generate_token(admin, "admin", "", None, &state.config.jwt_secret, 1).unwrap();
    assert_eq!(
        call(&app, "/api/customer/project-sites", None, &admin_token)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    sqlx::query("INSERT INTO customer_sites(customer_id,name,address_line,city,state,pincode,contact_person,contact_phone) VALUES($1,'Site','Manual address','','','','','')").bind(customer).execute(&db).await.unwrap();
    let (_, hub) = call(&app, "/api/customer/project-sites", None, &token).await;
    let original = hub["sites"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == json!(site))
        .unwrap();
    assert_eq!(
        original["official_quotations"], 1,
        "Ambiguous legacy names must not double-attribute quotations"
    );
    let other = hub["sites"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] != json!(site))
        .unwrap();
    assert_eq!(other["official_quotations"], 0);
    assert_eq!(other["orders_count"], 0);
    assert_eq!(other["delivered_m3"], 0.0);
    assert!(other["latest_order"].is_null());
    assert!(other["upcoming_delivery"].is_null());
}

#[sqlx::test]
async fn support_threads_bind_orders_retries_messages_and_mutations_to_the_customer(db: PgPool) {
    let (state, app, customer, plant, token) = fixture(&db).await;
    let (_, placed) = call(
        &app,
        "/api/customer/orders",
        Some(order(plant, "support-linked-order")),
        &token,
    )
    .await;
    let payload = json!({"category":"ORDER","message":"Delivery timing needs review","order_id":placed["id"],"escalate":true,"request_id":"support-synthetic-request-1"});
    let foreign = identity(&db, "customer").await;
    let foreign_token =
        generate_token(foreign, "customer", "", None, &state.config.jwt_secret, 1).unwrap();
    assert_eq!(
        call(
            &app,
            "/api/assistant/support",
            Some(payload.clone()),
            &foreign_token
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    let mut help = payload.clone();
    help["escalate"] = json!(false);
    let (_, help) = call(&app, "/api/assistant/support", Some(help), &token).await;
    assert!(help["case_id"].is_null());
    assert_eq!(help["action"], "OPEN_ORDERS");
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM support_cases WHERE user_id=$1")
            .bind(customer)
            .fetch_one(&db)
            .await
            .unwrap(),
        0
    );
    let (a, b) = tokio::join!(
        call(
            &app,
            "/api/assistant/support",
            Some(payload.clone()),
            &token
        ),
        call(
            &app,
            "/api/assistant/support",
            Some(payload.clone()),
            &token
        )
    );
    assert_eq!(a.0, StatusCode::OK);
    assert_eq!(b.0, StatusCode::OK);
    assert_eq!(a.1["case_id"], b.1["case_id"]);
    assert_eq!(a.1["case_status"], "OPEN");
    let case = a.1["case_id"].as_str().unwrap().parse::<Uuid>().unwrap();
    let detail = format!("/api/assistant/support/cases/{case}");
    let replies = format!("{detail}/replies");
    let mut changed = payload;
    changed["message"] = json!("Changed request");
    assert_eq!(
        call(&app, "/api/assistant/support", Some(changed), &token)
            .await
            .0,
        StatusCode::CONFLICT
    );
    let (_, listed) = call(&app, "/api/assistant/support/cases", None, &token).await;
    assert_eq!(listed["cases"][0]["case_number"], a.1["case_number"]);
    assert_eq!(
        listed["cases"][0]["messages"][0]["message"],
        "Delivery timing needs review"
    );
    assert_eq!(
        call(&app, &detail, None, &foreign_token).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(
            &app,
            &replies,
            Some(json!({"message":"Unauthorized reply"})),
            &foreign_token
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    for role in ["admin", "owner", "dispatcher", "authority", "central_admin"] {
        let user = identity(&db, role).await;
        let denied = generate_token(user, role, "", None, &state.config.jwt_secret, 1).unwrap();
        assert_eq!(
            call(&app, &detail, None, &denied).await.0,
            if role == "dispatcher" {
                StatusCode::UNAUTHORIZED
            } else {
                StatusCode::FORBIDDEN
            }
        );
        assert_eq!(
            call(
                &app,
                &replies,
                Some(json!({"message":"Unauthorized reply"})),
                &denied
            )
            .await
            .0,
            if role == "dispatcher" {
                StatusCode::UNAUTHORIZED
            } else {
                StatusCode::FORBIDDEN
            }
        );
        assert_eq!(
            call(&app, "/api/assistant/support/staff/cases", None, &denied)
                .await
                .0,
            if role == "dispatcher" {
                StatusCode::UNAUTHORIZED
            } else {
                StatusCode::FORBIDDEN
            }
        );
        assert_eq!(
            call(
                &app,
                &format!("{detail}/status"),
                Some(json!({"status":"CLOSED"})),
                &denied
            )
            .await
            .0,
            if role == "dispatcher" {
                StatusCode::UNAUTHORIZED
            } else {
                StatusCode::FORBIDDEN
            }
        );
    }
    assert_eq!(
        call(
            &app,
            &replies,
            Some(json!({"message":"Private customer note","internal":true})),
            &token
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(
            &app,
            &replies,
            Some(json!({"message":"OTP is 123456"})),
            &token
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        call(
            &app,
            &replies,
            Some(json!({"message":"Please confirm the revised timing","internal":false})),
            &token
        )
        .await
        .0,
        StatusCode::OK
    );
    sqlx::query("INSERT INTO support_case_replies(case_id,sender_id,is_staff,message,internal) VALUES($1,$2,TRUE,'Internal triage',TRUE)").bind(case).bind(customer).execute(&db).await.unwrap();
    let (_, visible) = call(&app, &detail, None, &token).await;
    assert_eq!(visible["case"]["messages"].as_array().unwrap().len(), 2);
    assert_eq!(
        visible["case"]["latest_note"],
        "Please confirm the revised timing"
    );
    assert_eq!(visible["case"]["messages"][1]["author"], "CUSTOMER");
    sqlx::query("UPDATE support_cases SET status='CLOSED' WHERE id=$1")
        .bind(case)
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(
        call(
            &app,
            &replies,
            Some(json!({"message":"Cannot append after closure"})),
            &token
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM support_cases WHERE user_id=$1")
            .bind(customer)
            .fetch_one(&db)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM support_case_replies WHERE case_id=$1")
            .bind(case)
            .fetch_one(&db)
            .await
            .unwrap(),
        3
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM audit_logs WHERE resource_id=$1 AND action='support.case.create'"
        )
        .bind(case.to_string())
        .fetch_one(&db)
        .await
        .unwrap(),
        1
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM audit_logs WHERE resource_id=$1 AND action='support.case.reply'"
        )
        .bind(case.to_string())
        .fetch_one(&db)
        .await
        .unwrap(),
        1
    );
}

#[sqlx::test]
async fn actual_customer_and_owner_dashboards_return_the_mobile_contract_and_scoped_quantities(
    db: PgPool,
) {
    // Force a PostgreSQL session date that differs from the plant's date.
    let (today, session_timezone): (chrono::NaiveDate, String) = sqlx::query_as(
        "SELECT (NOW() AT TIME ZONE 'Asia/Kolkata')::date,
           CASE WHEN (NOW() AT TIME ZONE 'Pacific/Pago_Pago')::date =
                     (NOW() AT TIME ZONE 'Asia/Kolkata')::date
                THEN 'Pacific/Kiritimati' ELSE 'Pacific/Pago_Pago' END",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    let options = db.connect_options().as_ref().clone();
    let db = sqlx::postgres::PgPoolOptions::new()
        .after_connect(move |connection, _| {
            let session_timezone = session_timezone.clone();
            Box::pin(async move {
                sqlx::query("SELECT set_config('TimeZone', $1, false)")
                    .bind(session_timezone)
                    .execute(connection)
                    .await?;
                Ok(())
            })
        })
        .connect_with(options)
        .await
        .unwrap();
    let session_date: chrono::NaiveDate = sqlx::query_scalar("SELECT CURRENT_DATE")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_ne!(session_date, today);

    let (state, app, _, plant, token) = fixture(&db).await;
    let (_, placed) = call(
        &app,
        "/api/customer/orders",
        Some(order(plant, "dashboard-real-order")),
        &token,
    )
    .await;
    let id = placed["id"].as_str().unwrap().parse::<Uuid>().unwrap();
    sqlx::query("UPDATE orders SET delivery_date=$2 WHERE id=$1")
        .bind(id)
        .bind(today)
        .execute(&db)
        .await
        .unwrap();
    let (status, home) = call(&app, "/api/customer/home", None, &token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(home["name"], "Customer");
    assert_eq!(home["kyc_status"], "VERIFIED");
    assert_eq!(home["recent_orders"][0]["quantity"], 6.0);
    assert_eq!(home["recent_orders"][0]["id"], placed["id"]);
    assert_eq!(home["active_order"]["id"], placed["id"]);
    assert_eq!(home["active_order"]["status"], "PENDING");
    assert_eq!(home["unread_notifications"], 0);
    assert!(home["nearby_plants"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["id"] == json!(plant) && p["order_enabled"] == true));
    let owner: Uuid = sqlx::query_scalar("SELECT owner_id FROM rmc_plants WHERE id=$1")
        .bind(plant)
        .fetch_one(&db)
        .await
        .unwrap();
    let owner_token =
        generate_token(owner, "owner", "", None, &state.config.jwt_secret, 1).unwrap();
    let (status, home) = call(&app, "/api/owner/home", None, &owner_token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(home["plant_count"], 1);
    assert_eq!(home["plants"][0]["id"], json!(plant));
    assert_eq!(home["cards"]["pending_approvals"], 1);
    assert_eq!(home["cards"]["todays_orders"], 1);
    assert_eq!(home["cards"]["ordered_qty"], 6.0);
    assert_eq!(home["cards"]["delivered_qty"], 0.0);
    assert_eq!(home["pending_orders"][0]["quantity"], 6.0);
    assert_eq!(home["pending_orders"][0]["status"], "PENDING");
    let (status, orders) = call(&app, "/api/owner/orders?today=true", None, &owner_token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(orders["orders"].as_array().unwrap().len(), 1);
    assert_eq!(orders["orders"][0]["id"], placed["id"]);
    let load:Uuid=sqlx::query_scalar("INSERT INTO order_loads(order_id,load_number,quantity_m3,status,dispatched_at) VALUES($1,1,6,'delivered',NOW()) RETURNING id").bind(id).fetch_one(&db).await.unwrap();
    sqlx::query(
        "INSERT INTO proof_of_deliveries(load_id,receiver_name,receiver_phone,delivered_quantity,delivered_at)
         VALUES($1,'Synthetic receiver','0',5.5,$2::date::timestamp AT TIME ZONE 'Asia/Kolkata')",
    )
    .bind(load)
    .bind(today)
    .execute(&db)
    .await
    .unwrap();
    let (_, home) = call(&app, "/api/owner/home", None, &owner_token).await;
    assert_eq!(home["cards"]["dispatched_qty"], 6.0);
    assert_eq!(home["cards"]["delivered_qty"], 5.5);
    let (status, insights) = call(&app, "/api/owner/insights", None, &owner_token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(insights["labels"].as_array().unwrap().len(), 7);
    assert_eq!(insights["dates"][6], json!(today));
    assert_eq!(insights["ordered"][6], 6.0);
    assert_eq!(insights["delivered"][6], 5.5);
    assert_eq!(insights["totals"]["payments"], 0.0);
    for role in ["owner", "admin"] {
        let other = identity(&db, role).await;
        let other_token =
            generate_token(other, role, "", None, &state.config.jwt_secret, 1).unwrap();
        let (_, home) = call(&app, "/api/owner/home", None, &other_token).await;
        assert_eq!(home["plant_count"], 0);
        assert_eq!(home["cards"]["ordered_qty"], 0.0);
        assert!(home["pending_orders"].as_array().unwrap().is_empty());
        let (_, insights) = call(&app, "/api/owner/insights", None, &other_token).await;
        assert_eq!(insights["totals"]["delivered"], 0.0);
        if role == "admin" {
            sqlx::query("INSERT INTO plant_staff(plant_id,user_id,role) VALUES($1,$2,'admin')")
                .bind(plant)
                .bind(other)
                .execute(&db)
                .await
                .unwrap();
            support::approve_fixture_assignments(&db).await;
            assert_eq!(
                call(&app, "/api/owner/home", None, &other_token).await.1["plant_count"],
                1
            );
        }
        assert_eq!(
            call(&app, "/api/customer/home", None, &other_token).await.0,
            StatusCode::FORBIDDEN
        );
    }
}

async fn quality_fixture(db: &PgPool) -> (AppState, Router, Uuid, Uuid, Uuid, String) {
    let (state, app, _, plant, customer_token) = fixture(db).await;
    let created = call(
        &app,
        "/api/customer/orders",
        Some(order(plant, "quality-order")),
        &customer_token,
    )
    .await;
    assert_eq!(created.0, StatusCode::OK);
    let order = Uuid::parse_str(created.1["id"].as_str().unwrap()).unwrap();
    let engineer = identity(db, "quality_engineer").await;
    sqlx::query("INSERT INTO plant_staff(plant_id,user_id,role) VALUES($1,$2,'quality_engineer')")
        .bind(plant)
        .bind(engineer)
        .execute(db)
        .await
        .unwrap();
    // An authenticated Quality Engineer needs an explicit Owner-approved
    // module grant; test fixtures must not rely on the old missing gate.
    let owner: Uuid = sqlx::query_scalar("SELECT owner_id FROM rmc_plants WHERE id=$1")
        .bind(plant)
        .fetch_one(db)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO plant_staff_module_permissions
         (plant_id,user_id,module_key,can_view,can_edit,can_approve,can_create,can_export,updated_by)
         VALUES($1,$2,'quality_register',TRUE,TRUE,FALSE,TRUE,FALSE,$3)",
    )
    .bind(plant)
    .bind(engineer)
    .bind(owner)
    .execute(db)
    .await
    .unwrap();
    let token = generate_token(
        engineer,
        "quality_engineer",
        "",
        None,
        &state.config.jwt_secret,
        1,
    )
    .unwrap();
    (state, app, engineer, plant, order, token)
}

#[sqlx::test]
async fn revoked_quality_module_grants_block_api_reads_and_writes(db: PgPool) {
    let (_, app, engineer, plant, order, token) = quality_fixture(&db).await;
    let payload = json!({"order_id":order,"slump_mm":120,"result":"PASS"});

    let (status, _) = call(&app, "/api/staff/quality", Some(payload), &token).await;
    assert_eq!(status, StatusCode::OK);

    sqlx::query(
        "UPDATE plant_staff_module_permissions SET can_create=FALSE,can_edit=FALSE
         WHERE plant_id=$1 AND user_id=$2 AND module_key='quality_register'",
    )
    .bind(plant)
    .bind(engineer)
    .execute(&db)
    .await
    .unwrap();
    let second = json!({"order_id":order,"slump_mm":125,"result":"FAIL"});
    let (status, _) = call(&app, "/api/staff/quality", Some(second), &token).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM cube_tests WHERE order_id=$1")
        .bind(order)
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(count, 1);

    // View permission remains independently effective until revoked.
    let (status, _) = call(&app, &format!("/api/staff/quality/{order}"), None, &token).await;
    assert_eq!(status, StatusCode::OK);
    sqlx::query(
        "UPDATE plant_staff_module_permissions SET can_view=FALSE
         WHERE plant_id=$1 AND user_id=$2 AND module_key='quality_register'",
    )
    .bind(plant)
    .bind(engineer)
    .execute(&db)
    .await
    .unwrap();
    let (status, _) = call(&app, &format!("/api/staff/quality/{order}"), None, &token).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[sqlx::test]
async fn engineer_quality_keeps_explicit_evidence_and_atomic_retry_history(db: PgPool) {
    let (_, app, engineer, _, order, token) = quality_fixture(&db).await;
    let payload = json!({"order_id":order,"slump_mm":120,"cube_7d":22.35,"result":"FAIL","remarks":"Engineer review required","temperature_celsius":29.25,"visual_inspection":"Segregation observed","request_id":"inspection-retry"});
    let (a, b) = tokio::join!(
        call(&app, "/api/staff/quality", Some(payload.clone()), &token),
        call(&app, "/api/staff/quality", Some(payload.clone()), &token)
    );
    assert_eq!(a.0, StatusCode::OK);
    assert_eq!(b.0, StatusCode::OK);
    assert_eq!(a.1["test_id"], b.1["test_id"]);
    let legacy: (Option<BigDecimal>,Option<BigDecimal>,bool,Option<i32>,String)=sqlx::query_as("SELECT expected_strength_mpa,actual_strength_mpa,passed,test_interval_days,record_source FROM cube_tests WHERE order_id=$1").bind(order).fetch_one(&db).await.unwrap();
    assert_eq!(
        legacy,
        (None, None, false, Some(7), "ENGINEER_INSPECTION".into())
    );
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM audit_logs WHERE user_id=$1 AND action='quality.record'",
    )
    .bind(engineer)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(count, 1);
    let mut changed = payload.clone();
    changed["slump_mm"] = json!(125);
    assert_eq!(
        call(&app, "/api/staff/quality", Some(changed.clone()), &token)
            .await
            .0,
        StatusCode::CONFLICT
    );
    changed["request_id"] = json!("inspection-new");
    changed["cube_28d"] = json!(32.75);
    changed["result"] = json!("PASS");
    assert_eq!(
        call(&app, "/api/staff/quality", Some(changed), &token)
            .await
            .0,
        StatusCode::OK
    );
    let detail = call(&app, &format!("/api/staff/quality/{order}"), None, &token).await;
    assert_eq!(detail.0, StatusCode::OK);
    assert_eq!(detail.1["quality_tests"].as_array().unwrap().len(), 2);
    assert_eq!(detail.1["test"]["cube_28d"], 32.75);
    assert_eq!(detail.1["test"]["cube_7d"], 22.35);
    assert_eq!(detail.1["test"]["temperature_celsius"], 29.25);
    assert_eq!(
        detail.1["test"]["visual_inspection"],
        "Segregation observed"
    );
    assert_eq!(detail.1["quality_tests"][1]["result"], "FAIL");
    assert!(detail.1["quality_tests"][1]["cube_28d"].is_null());
}

#[sqlx::test]
async fn quality_rejects_blank_implicit_invalid_and_mismatched_measurements(db: PgPool) {
    let (_, app, _, _, order, token) = quality_fixture(&db).await;
    let cases = vec![
        json!({"order_id":order,"result":"PASS"}),
        json!({"order_id":order,"slump_mm":120}),
        json!({"order_id":order,"slump_mm":120,"result":"APPROVED"}),
        json!({"order_id":order,"slump_mm":-1,"result":"PASS"}),
        json!({"order_id":order,"slump_mm":1001,"result":"PASS"}),
        json!({"order_id":order,"slump_mm":120,"slump_tested_mm":130,"result":"PASS"}),
        json!({"order_id":order,"cube_7d":-1,"result":"PASS"}),
        json!({"order_id":order,"cube_28d":1001,"result":"PASS"}),
        json!({"order_id":order,"cube_28d":25.123,"result":"PASS"}),
        json!({"order_id":order,"actual_water":2001,"result":"PASS"}),
        json!({"order_id":order,"temperature_celsius":101,"result":"PASS"}),
        json!({"order_id":order,"slump_mm":120,"result":"PASS","remarks":"x".repeat(2001)}),
        json!({"order_id":order,"slump_mm":120,"result":"PASS","sample_date":"2099-01-02","tested_on":"2099-01-01"}),
        json!({"order_id":order,"slump_mm":120,"result":"PASS","sample_date":"2020-01-02","tested_on":"2020-01-01"}),
        json!({"order_id":order,"slump_mm":120,"result":"PASS","request_id":""}),
    ];
    for payload in cases {
        assert_eq!(
            call(&app, "/api/staff/quality", Some(payload), &token)
                .await
                .0,
            StatusCode::BAD_REQUEST
        );
    }
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM cube_tests WHERE order_id=$1")
        .bind(order)
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(count, 0);
    let valid = json!({"order_id":order,"slump_tested_mm":0,"result":"FAIL"});
    assert_eq!(
        call(&app, "/api/staff/quality", Some(valid), &token)
            .await
            .0,
        StatusCode::OK
    );
    let detail = call(&app, &format!("/api/staff/quality/{order}"), None, &token)
        .await
        .1;
    assert_eq!(detail["test"]["slump_mm"], 0);
    assert!(detail["test"]["cube_7d"].is_null());
    assert!(detail["test"]["cube_28d"].is_null());
}

#[sqlx::test]
async fn quality_recording_requires_active_plant_engineer_and_matching_load(db: PgPool) {
    let (state, app, engineer, plant, order, token) = quality_fixture(&db).await;
    let payload = json!({"order_id":order,"slump_mm":120,"result":"PASS"});
    for role in [
        "owner",
        "plant_owner",
        "admin",
        "supervisor",
        "operator",
        "customer",
        "driver",
        "dispatcher",
        "accountant",
        "fleet_manager",
        "store_manager",
    ] {
        let id = identity(&db, role).await;
        let other = generate_token(id, role, "", None, &state.config.jwt_secret, 1).unwrap();
        assert_eq!(
            call(&app, "/api/staff/quality", Some(payload.clone()), &other)
                .await
                .0,
            if trackmyrmc_backend::routes::staff_lifecycle::ROLES.contains(&role) {
                StatusCode::UNAUTHORIZED
            } else {
                StatusCode::FORBIDDEN
            }
        );
    }
    // A JWT claiming a different privileged role than the current database role
    // must be rejected at authentication (401), before endpoint authorization (403).
    for role in ["authority", "central_admin"] {
        let mismatched =
            generate_token(engineer, role, "", None, &state.config.jwt_secret, 1).unwrap();
        assert_eq!(
            call(
                &app,
                "/api/staff/quality",
                Some(payload.clone()),
                &mismatched
            )
            .await
            .0,
            StatusCode::UNAUTHORIZED
        );
    }
    let outsider = identity(&db, "quality_engineer").await;
    let other = generate_token(
        outsider,
        "quality_engineer",
        "",
        None,
        &state.config.jwt_secret,
        1,
    )
    .unwrap();
    assert_eq!(
        call(&app, "/api/staff/quality", Some(payload.clone()), &other)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    sqlx::query("UPDATE plant_staff SET is_active=FALSE WHERE user_id=$1")
        .bind(engineer)
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(
        call(&app, "/api/staff/quality", Some(payload.clone()), &token)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    sqlx::query("UPDATE plant_staff SET is_active=TRUE WHERE user_id=$1")
        .bind(engineer)
        .execute(&db)
        .await
        .unwrap();
    let other_order:Uuid=sqlx::query_scalar("INSERT INTO orders(order_number,customer_id,plant_id,site_id,concrete_grade,total_quantity_m3,delivery_date,delivery_time_slot,total_amount) SELECT 'OTHER-QUALITY',customer_id,plant_id,site_id,concrete_grade,6,delivery_date,delivery_time_slot,total_amount FROM orders WHERE id=$1 RETURNING id").bind(order).fetch_one(&db).await.unwrap();
    let load: Uuid = sqlx::query_scalar(
        "INSERT INTO order_loads(order_id,load_number,quantity_m3) VALUES($1,1,6) RETURNING id",
    )
    .bind(other_order)
    .fetch_one(&db)
    .await
    .unwrap();
    let mut mismatched = payload.clone();
    mismatched["load_id"] = json!(load);
    assert_eq!(
        call(&app, "/api/staff/quality", Some(mismatched), &token)
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    sqlx::query("UPDATE order_loads SET order_id=$1 WHERE id=$2")
        .bind(order)
        .bind(load)
        .execute(&db)
        .await
        .unwrap();
    let on_load =
        json!({"load_id":load,"slump_mm":130,"result":"FAIL","request_id":"load-inspection"});
    assert_eq!(
        call(&app, "/api/staff/quality", Some(on_load), &token)
            .await
            .0,
        StatusCode::OK
    );
    sqlx::query("UPDATE rmc_plants SET is_active=FALSE WHERE id=$1")
        .bind(plant)
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(
        call(&app, "/api/staff/quality", Some(payload), &token)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
}

#[sqlx::test]
async fn home_tracking_selects_pending_and_preserves_completed_history(db: PgPool) {
    let (_, app, _, plant, token) = fixture(&db).await;
    let (_, empty) = call(&app, "/api/customer/home", None, &token).await;
    assert!(empty["active_order"].is_null());
    assert_eq!(empty["recent_orders"].as_array().unwrap().len(), 0);
    let (_, created) = call(
        &app,
        "/api/customer/orders",
        Some(order(plant, "home-tracking")),
        &token,
    )
    .await;
    let id = Uuid::parse_str(created["id"].as_str().unwrap()).unwrap();
    let (status, home) = call(&app, "/api/customer/home", None, &token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(home["active_order"]["id"], id.to_string());
    let (_, tracking) = call(
        &app,
        &format!("/api/customer/orders/{id}/tracking"),
        None,
        &token,
    )
    .await;
    assert_eq!(tracking["active"], false);
    assert_eq!(tracking["challan_available"], false);
    sqlx::query("UPDATE orders SET status='delivered' WHERE id=$1")
        .bind(id)
        .execute(&db)
        .await
        .unwrap();
    let (_, home) = call(&app, "/api/customer/home", None, &token).await;
    assert!(home["active_order"].is_null());
    assert_eq!(home["recent_orders"][0]["id"], id.to_string());
}

#[sqlx::test]
async fn owner_dashboard_filters_are_paginated_and_plant_scoped(db: PgPool) {
    let (state, app, _, plant, customer_token) = fixture(&db).await;
    let owner: Uuid = sqlx::query_scalar("SELECT owner_id FROM rmc_plants WHERE id=$1")
        .bind(plant)
        .fetch_one(&db)
        .await
        .unwrap();
    let token = generate_token(owner, "owner", "", None, &state.config.jwt_secret, 1).unwrap();
    let mut ids = Vec::new();
    for key in ["owner-page-a", "owner-page-b", "owner-page-c"] {
        let (_, body) = call(
            &app,
            "/api/customer/orders",
            Some(order(plant, key)),
            &customer_token,
        )
        .await;
        ids.push(body["id"].as_str().unwrap().parse::<Uuid>().unwrap());
    }
    sqlx::query("UPDATE orders SET status='in_production' WHERE id=$1")
        .bind(ids[0])
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("UPDATE orders SET status='completed' WHERE id=$1")
        .bind(ids[1])
        .execute(&db)
        .await
        .unwrap();
    let (status, first) = call(&app, "/api/owner/orders?limit=1", None, &token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(first["orders"].as_array().unwrap().len(), 1);
    assert_eq!(first["has_more"], true);
    let (_, second) = call(&app, "/api/owner/orders?limit=1&offset=1", None, &token).await;
    assert_ne!(first["orders"][0]["id"], second["orders"][0]["id"]);
    for (filter, expected) in [
        ("processing", ids[0]),
        ("delivered", ids[1]),
        ("pending", ids[2]),
    ] {
        let (_, body) = call(
            &app,
            &format!("/api/owner/orders?status={filter}&q=Site&grade=M25"),
            None,
            &token,
        )
        .await;
        assert_eq!(body["orders"].as_array().unwrap().len(), 1);
        assert_eq!(body["orders"][0]["id"], json!(expected));
    }
    let (_, literal) = call(&app, "/api/owner/orders?q=%25", None, &token).await;
    assert_eq!(literal["orders"], json!([]));
    let other = identity(&db, "owner").await;
    let other_token =
        generate_token(other, "owner", "", None, &state.config.jwt_secret, 1).unwrap();
    let (_, scoped) = call(
        &app,
        &format!("/api/owner/orders?plant_id={plant}&q=Site"),
        None,
        &other_token,
    )
    .await;
    assert_eq!(scoped["orders"], json!([]));
    assert_eq!(
        call(&app, "/api/owner/orders", None, &customer_token)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(&app, "/api/owner/orders?status=unknown", None, &token)
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    let (_, home) = call(&app, "/api/owner/home", None, &token).await;
    assert_eq!(home["cards"]["active_staff"], 0);
    assert_eq!(home["cards"]["dispatched_loads"], 0);
}

#[sqlx::test]
async fn visibility_hold_hides_discovery_blocks_new_orders_and_can_be_restored(db: PgPool) {
    let (_, app, _, plant, token) = fixture(&db).await;
    let (status, listed) = call(&app, "/api/customer/plants", None, &token).await;
    assert_eq!(status, StatusCode::OK);
    assert!(listed["plants"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["id"] == plant.to_string()));

    let owner: Uuid = sqlx::query_scalar("SELECT owner_id FROM rmc_plants WHERE id=$1")
        .bind(plant)
        .fetch_one(&db)
        .await
        .unwrap();
    sqlx::query("UPDATE rmc_plants SET google_place_id='test-linked-place-hold' WHERE id=$1")
        .bind(plant)
        .execute(&db)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO plant_admin_controls(plant_id,discovery_visible,changed_by,change_reason)
         VALUES($1,FALSE,$2,'Compliance review pending; hide from customer discovery')",
    )
    .bind(plant)
    .bind(owner)
    .execute(&db)
    .await
    .unwrap();

    let (status, listed) = call(&app, "/api/customer/plants", None, &token).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!listed["plants"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["id"] == plant.to_string()));

    let (status, search) = call(
        &app,
        "/api/customer/plants/search",
        Some(json!({"lat":19.0,"lng":73.0,"radius_km":50.0,"grade":"M25"})),
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{search}");
    assert!(!search["plants"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["id"] == plant.to_string()));

    let (status, compare) = call(
        &app,
        "/api/customer/compare-plants?grade=M25&quantity=6",
        None,
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{compare}");
    assert_eq!(compare["count"], 0);

    let (status, _) = call(
        &app,
        "/api/customer/orders",
        Some(order(plant, "held-plant-order")),
        &token,
    )
    .await;
    assert!(matches!(
        status,
        StatusCode::NOT_FOUND | StatusCode::CONFLICT
    ));

    let (status, _) = call(
        &app,
        "/api/customer/plants/google-quote-interest",
        Some(json!({"google_place_id":"test-linked-place-hold"})),
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Existing customer and mobile sessions cannot mutate the web-only governance record.
    let (status, _) = call(
        &app,
        &format!("/api/control-center/plants/{plant}/governance"),
        Some(json!({"kind":"visibility","value":"VISIBLE","reason":"Unauthorized change attempt"})),
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let active: bool = sqlx::query_scalar("SELECT is_active FROM rmc_plants WHERE id=$1")
        .bind(plant)
        .fetch_one(&db)
        .await
        .unwrap();
    assert!(active, "Visibility holds must not deactivate the plant");

    sqlx::query("UPDATE plant_admin_controls SET discovery_visible=TRUE WHERE plant_id=$1")
        .bind(plant)
        .execute(&db)
        .await
        .unwrap();
    let (status, restored) = call(&app, "/api/customer/plants", None, &token).await;
    assert_eq!(status, StatusCode::OK);
    assert!(restored["plants"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["id"] == plant.to_string()));
}

// Google Places exclusions are independent of a registered plant's active and onboarding status.
#[sqlx::test]
async fn exact_google_place_hold_blocks_unregistered_leads_and_linked_registered_search(
    db: PgPool,
) {
    let (_, app, _, plant, token) = fixture(&db).await;
    let owner: Uuid = sqlx::query_scalar("SELECT owner_id FROM rmc_plants WHERE id=$1")
        .bind(plant)
        .fetch_one(&db)
        .await
        .unwrap();
    sqlx::query("UPDATE rmc_plants SET google_place_id='external-test-place' WHERE id=$1")
        .bind(plant)
        .execute(&db)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO google_plant_visibility_exclusions(place_id,is_visible,changed_by,change_reason)
         VALUES('external-test-place',FALSE,$1,'Block Google-linked listing during audit'),
               ('unregistered-test-place',FALSE,$1,'Block unrelated Google listing during audit')"
    ).bind(owner).execute(&db).await.unwrap();

    let (status, listing) = call(&app, "/api/customer/plants", None, &token).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!listing["plants"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["id"] == plant.to_string()));

    let (status, _) = call(
        &app,
        "/api/customer/plants/google-quote-interest",
        Some(json!({"google_place_id":"unregistered-test-place"})),
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = call(
        &app,
        "/api/customer/orders",
        Some(order(plant, "external-place-blocked-order")),
        &token,
    )
    .await;
    assert!(matches!(
        status,
        StatusCode::NOT_FOUND | StatusCode::CONFLICT
    ));

    sqlx::query("UPDATE google_plant_visibility_exclusions SET is_visible=TRUE WHERE place_id='external-test-place'")
        .execute(&db).await.unwrap();
    let (status, listing) = call(&app, "/api/customer/plants", None, &token).await;
    assert_eq!(status, StatusCode::OK);
    assert!(listing["plants"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["id"] == plant.to_string()));
}

#[sqlx::test]
async fn editable_draft_is_customer_scoped_and_has_no_order_side_effects(db: PgPool) {
    let (state, app, customer, _plant, token) = fixture(&db).await;
    sqlx::query("UPDATE user_profiles SET kyc_status='unverified' WHERE user_id=$1")
        .bind(customer)
        .execute(&db)
        .await
        .unwrap();
    let form = json!({"plant_id":null,"grade":null,"quantity":"6","date":"2026-12-01","time":"10:00","site_name":"Unfinished","address":"","contact":"Contact","mobile":"","notes":"","payment_mode":null,"quotation_id":null,"site_id":null,"lat":null,"lng":null,"pump_required":true});
    let (status, created) = call(
        &app,
        "/api/customer/order-drafts",
        Some(json!({"form":form})),
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let id = created["id"].as_str().unwrap();
    let (status, restored) = call(
        &app,
        &format!("/api/customer/order-drafts/{id}"),
        None,
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(restored["form"]["pump_required"], true);
    assert_eq!(restored["form"]["site_name"], "Unfinished");
    let foreign = identity(&db, "customer").await;
    let foreign_token =
        generate_token(foreign, "customer", "", None, &state.config.jwt_secret, 1).unwrap();
    assert_eq!(
        call(
            &app,
            &format!("/api/customer/order-drafts/{id}"),
            None,
            &foreign_token
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(
            &app,
            "/api/customer/order-drafts",
            Some(json!({"id":id,"form":restored["form"]})),
            &foreign_token
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM orders WHERE customer_id=$1")
            .bind(customer)
            .fetch_one(&db)
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM notifications WHERE user_id=$1")
            .bind(customer)
            .fetch_one(&db)
            .await
            .unwrap(),
        0
    );
}

#[sqlx::test]
async fn provisional_requires_verified_review_and_is_converted_at_most_once(db: PgPool) {
    let (state, app, customer, plant, token) = fixture(&db).await;
    sqlx::query("UPDATE user_profiles SET kyc_status='unverified' WHERE user_id=$1")
        .bind(customer)
        .execute(&db)
        .await
        .unwrap();
    let date = (chrono::Utc::now().date_naive() + chrono::Duration::days(1)).to_string();
    let form = json!({"plant_id":plant.to_string(),"grade":"M25","quantity":"6","date":date,"time":"10:00","site_name":"Site","address":"Manual address","contact":"Site Contact","mobile":"9876543210","notes":"","payment_mode":"ON_DELIVERY","quotation_id":null,"site_id":null,"lat":null,"lng":null,"pump_required":true});
    let (_, draft) = call(
        &app,
        "/api/customer/order-drafts",
        Some(json!({"form":form})),
        &token,
    )
    .await;
    let draft_id = draft["id"].as_str().unwrap();
    let path = format!("/api/customer/order-drafts/{draft_id}/provisional");
    let (a, b) = tokio::join!(
        call(&app, &path, Some(json!({})), &token),
        call(&app, &path, Some(json!({})), &token)
    );
    assert_eq!(a.0, StatusCode::OK);
    assert_eq!(b.0, StatusCode::OK);
    assert_eq!(a.1["id"], b.1["id"]);
    let provisional = a.1["id"].as_str().unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM orders WHERE customer_id=$1")
            .bind(customer)
            .fetch_one(&db)
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM notifications WHERE notification_type='provisional_request'"
        )
        .fetch_one(&db)
        .await
        .unwrap(),
        2
    );
    sqlx::query(
        "UPDATE customer_provisional_requests SET created_at=NOW()-INTERVAL '2 hours' WHERE id=$1",
    )
    .bind(provisional.parse::<Uuid>().unwrap())
    .execute(&db)
    .await
    .unwrap();
    assert_eq!(
        trackmyrmc_backend::services::provisional_reminders::tick(&db, 1)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        trackmyrmc_backend::services::provisional_reminders::tick(&db, 1)
            .await
            .unwrap(),
        0
    );
    let owner: Uuid = sqlx::query_scalar("SELECT owner_id FROM rmc_plants WHERE id=$1")
        .bind(plant)
        .fetch_one(&db)
        .await
        .unwrap();
    let owner_token =
        generate_token(owner, "owner", "", None, &state.config.jwt_secret, 1).unwrap();
    let other = identity(&db, "owner").await;
    let other_token =
        generate_token(other, "owner", "", None, &state.config.jwt_secret, 1).unwrap();
    let (_, rows) = call(&app, "/api/owner/provisional-requests", None, &owner_token).await;
    assert_eq!(rows["requests"].as_array().unwrap().len(), 1);
    assert_eq!(
        call(
            &app,
            &format!("/api/owner/provisional-requests/{provisional}/respond"),
            Some(json!({"message":"Please ask for a current quote"})),
            &other_token
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(
            &app,
            &format!("/api/owner/provisional-requests/{provisional}/respond"),
            Some(json!({"message":"Please ask for a current quote"})),
            &owner_token
        )
        .await
        .0,
        StatusCode::OK
    );
    let mut req = order(plant, "provisional-order-confirmation");
    req["provisional_request_id"] = json!(provisional);
    assert_eq!(
        call(&app, "/api/customer/orders", Some(req.clone()), &token)
            .await
            .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        call(
            &app,
            "/api/assistant/orders/prepare",
            Some(json!({"order":req})),
            &token
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(
            &app,
            &format!("/api/loads/orders/{provisional}"),
            Some(json!({"quantity_m3":1})),
            &owner_token
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    sqlx::query("UPDATE user_profiles SET kyc_status='verified' WHERE user_id=$1")
        .bind(customer)
        .execute(&db)
        .await
        .unwrap();
    let (_, revocation_intent) = call(
        &app,
        "/api/assistant/orders/prepare",
        Some(json!({"order":req})),
        &token,
    )
    .await;
    sqlx::query("UPDATE user_profiles SET kyc_status='unverified' WHERE user_id=$1")
        .bind(customer)
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(
        call(
            &app,
            "/api/assistant/orders/confirm",
            Some(json!({"intent_token":revocation_intent["intent_token"],"confirmed":true})),
            &token
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    sqlx::query("UPDATE user_profiles SET kyc_status='verified' WHERE user_id=$1")
        .bind(customer)
        .execute(&db)
        .await
        .unwrap();
    let (status, first) = call(
        &app,
        "/api/assistant/orders/prepare",
        Some(json!({"order":req})),
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    sqlx::query("UPDATE plant_rate_cards SET rate_per_m3=6000 WHERE plant_id=$1 AND grade='M25'")
        .bind(plant)
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(
        call(
            &app,
            "/api/assistant/orders/confirm",
            Some(json!({"intent_token":first["intent_token"],"confirmed":true})),
            &token
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    let (_, second) = call(
        &app,
        "/api/assistant/orders/prepare",
        Some(json!({"order":req})),
        &token,
    )
    .await;
    let confirmation = json!({"intent_token":second["intent_token"],"confirmed":true});
    let (status, placed) = call(
        &app,
        "/api/assistant/orders/confirm",
        Some(confirmation.clone()),
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(placed["order"]["status"], "pending");
    let (_, repeated) = call(
        &app,
        "/api/assistant/orders/confirm",
        Some(confirmation),
        &token,
    )
    .await;
    assert_eq!(placed["id"], repeated["id"]);
    let order_id = placed["id"].as_str().unwrap();
    let (_, recovered) = call(
        &app,
        &format!("/api/customer/order-drafts/{draft_id}"),
        None,
        &token,
    )
    .await;
    assert_eq!(recovered["provisional_status"], "CONVERTED");
    assert_eq!(recovered["provisional_order_id"], order_id);
    assert_eq!(
        call(
            &app,
            &format!("/api/loads/orders/{order_id}"),
            Some(json!({"quantity_m3":1})),
            &owner_token
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    let driver = identity(&db, "driver").await;
    let load: Uuid = sqlx::query_scalar("INSERT INTO order_loads(order_id,load_number,quantity_m3,status,driver_id) VALUES($1,1,1,'planned',$2) RETURNING id")
        .bind(order_id.parse::<Uuid>().unwrap()).bind(driver).fetch_one(&db).await.unwrap();
    sqlx::query("UPDATE user_profiles SET kyc_status='unverified' WHERE user_id=$1")
        .bind(customer)
        .execute(&db)
        .await
        .unwrap();
    for path in [
        format!("/api/owner/orders/{order_id}/approve"),
        format!("/api/owner/orders/{order_id}/payment-offer"),
        format!("/api/loads/orders/{order_id}"),
    ] {
        let body = if path.contains("/loads/orders/") {
            json!({"quantity_m3":1})
        } else {
            json!({})
        };
        assert_eq!(
            call(&app, &path, Some(body), &owner_token).await.0,
            StatusCode::FORBIDDEN
        );
    }
    assert!(matches!(
        trackmyrmc_backend::services::load_lifecycle::advance(&db, load, owner, "prepare").await,
        Err(trackmyrmc_backend::error::AppError::Forbidden(_))
    ));
    assert!(matches!(
        trackmyrmc_backend::repositories::dispatch_repo::record_pod(
            &db,
            trackmyrmc_backend::repositories::dispatch_repo::PodEvidence {
                load_id: load,
                driver_id: driver,
                receiver_name: "Receiver",
                receiver_phone: "9876543210",
                signature_url: None,
                photo_url: None,
                notes: None,
                delivered_quantity: 1.0
            }
        )
        .await,
        // A planned load cannot file POD; after dispatch, immutable delivery
        // evidence remains recordable even if the customer's KYC is revoked.
        Err(trackmyrmc_backend::error::AppError::Conflict(_))
    ));
    sqlx::query("UPDATE user_profiles SET kyc_status='verified' WHERE user_id=$1")
        .bind(customer)
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM orders WHERE customer_id=$1")
            .bind(customer)
            .fetch_one(&db)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        sqlx::query_scalar::<_, String>(
            "SELECT status FROM customer_provisional_requests WHERE id=$1"
        )
        .bind(provisional.parse::<Uuid>().unwrap())
        .fetch_one(&db)
        .await
        .unwrap(),
        "CONVERTED"
    );
}

#[sqlx::test]
async fn expired_provisional_request_is_not_visible_to_plant_or_convertible(db: PgPool) {
    let (state, app, customer, plant, token) = fixture(&db).await;
    let date = (chrono::Utc::now().date_naive() + chrono::Duration::days(1)).to_string();
    let form = json!({"plant_id":plant.to_string(),"grade":"M25","quantity":"6","date":date,"time":"10:00","site_name":"Site","address":"Address","contact":"Contact","mobile":"9876543210","notes":"","payment_mode":null,"quotation_id":null,"site_id":null,"lat":null,"lng":null,"pump_required":false});
    let (_, draft) = call(
        &app,
        "/api/customer/order-drafts",
        Some(json!({"form":form})),
        &token,
    )
    .await;
    let id = draft["id"].as_str().unwrap();
    let outsider = identity(&db, "customer").await;
    let outsider_token =
        generate_token(outsider, "customer", "", None, &state.config.jwt_secret, 1).unwrap();
    let path = format!("/api/customer/order-drafts/{id}/provisional");
    assert_eq!(
        call(&app, &path, Some(json!({})), &outsider_token).await.0,
        StatusCode::NOT_FOUND
    );
    let (_, submitted) = call(&app, &path, Some(json!({})), &token).await;
    let request = submitted["id"].as_str().unwrap();
    sqlx::query(
        "UPDATE customer_provisional_requests SET expires_at=NOW()-INTERVAL '1 second' WHERE id=$1",
    )
    .bind(request.parse::<Uuid>().unwrap())
    .execute(&db)
    .await
    .unwrap();
    let (_, restored) = call(
        &app,
        &format!("/api/customer/order-drafts/{id}"),
        None,
        &token,
    )
    .await;
    assert_eq!(restored["provisional_status"], "EXPIRED");
    let owner: Uuid = sqlx::query_scalar("SELECT owner_id FROM rmc_plants WHERE id=$1")
        .bind(plant)
        .fetch_one(&db)
        .await
        .unwrap();
    let owner_token =
        generate_token(owner, "owner", "", None, &state.config.jwt_secret, 1).unwrap();
    let (_, listed) = call(&app, "/api/owner/provisional-requests", None, &owner_token).await;
    assert_eq!(listed["requests"].as_array().unwrap().len(), 0);
    let mut req = order(plant, "expired-provisional-test");
    req["provisional_request_id"] = json!(request);
    assert_eq!(
        call(
            &app,
            "/api/assistant/orders/prepare",
            Some(json!({"order":req})),
            &token
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM orders WHERE customer_id=$1")
            .bind(customer)
            .fetch_one(&db)
            .await
            .unwrap(),
        0
    );
}

#[sqlx::test]
async fn prepared_order_uses_owned_site_details_and_detects_later_site_edits(db: PgPool) {
    let (_, app, customer, plant, token) = fixture(&db).await;
    let site: Uuid = sqlx::query_scalar("INSERT INTO customer_sites(customer_id,name,address_line,city,state,pincode,contact_person,contact_phone) VALUES($1,'Actual site','Actual address','','','','Site contact','9876543210') RETURNING id")
        .bind(customer).fetch_one(&db).await.unwrap();
    let mut req = order(plant, "review-site-details");
    req["site_id"] = json!(site);
    let (status, intent) = call(
        &app,
        "/api/assistant/orders/prepare",
        Some(json!({"order":req})),
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(intent["summary"]["site_name"], "Actual site");
    assert_eq!(intent["summary"]["site_address"], "Actual address");
    assert_eq!(intent["summary"]["site_contact"], "Site contact");
    sqlx::query("UPDATE customer_sites SET address_line='Changed after review' WHERE id=$1")
        .bind(site)
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(
        call(
            &app,
            "/api/assistant/orders/confirm",
            Some(json!({"intent_token":intent["intent_token"],"confirmed":true})),
            &token
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM orders WHERE customer_id=$1")
            .bind(customer)
            .fetch_one(&db)
            .await
            .unwrap(),
        0
    );
}

#[sqlx::test]
async fn compare_uses_one_current_verified_rate(db: PgPool) {
    let (_, app, _, plant, token) = fixture(&db).await;
    sqlx::query(
        "INSERT INTO plant_rate_cards(plant_id,grade,rate_per_m3,effective_from,effective_to) VALUES
         ($1,'M25',1111,CURRENT_DATE-5,CURRENT_DATE-1),
         ($1,'M25',2222,CURRENT_DATE+1,NULL)",
    ).bind(plant).execute(&db).await.unwrap();
    let path = "/api/customer/compare-plants?grade=M-25&quantity=6";
    let (status, body) = call(&app, path, None, &token).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["count"], 1);
    assert_eq!(body["estimates"][0]["rate_per_m3"], 5000.0);
    assert_eq!(body["estimates"][0]["verified"], true);
    assert_eq!(body["estimates"][0]["order_enabled"], true);
    assert!(body["estimates"][0]["service_area_km"].is_null());

    sqlx::query("UPDATE plant_listing_requests SET status='PENDING' WHERE plant_id=$1")
        .bind(plant)
        .execute(&db)
        .await
        .unwrap();
    let (status, body) = call(&app, path, None, &token).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["count"], 0);
}

#[sqlx::test]
async fn challan_is_load_specific_and_staff_is_plant_scoped(db: PgPool) {
    let (state, app, _, plant, token) = fixture(&db).await;
    let (status, created) = call(
        &app,
        "/api/customer/orders",
        Some(order(plant, "multiple-challans")),
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{created}");
    let order_id = Uuid::parse_str(created["id"].as_str().unwrap()).unwrap();
    let mut first_load = None;
    for number in [1, 2] {
        let load: Uuid = sqlx::query_scalar(
            "INSERT INTO order_loads(order_id,load_number,quantity_m3,status)
             VALUES($1,$2,3,'delivered') RETURNING id",
        )
        .bind(order_id)
        .bind(number)
        .fetch_one(&db)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO challans(load_id,challan_number,plant_code,customer_name,site_address,concrete_grade,quantity_m3,mixer_number,driver_name)
             VALUES($1,$2,'TEST','Customer','Fixture site','M25',3,$3,'Fixture driver')",
        ).bind(load).bind(format!("CH-{number}")).bind(format!("TM-{number}"))
            .execute(&db).await.unwrap();
        first_load.get_or_insert(load);
    }

    let path = format!("/api/customer/orders/{order_id}/challan");
    let (status, body) = call(&app, &path, None, &token).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["challans"].as_array().unwrap().len(), 2);

    let (status, body) = call(
        &app,
        &format!("{path}/{}", first_load.unwrap()),
        None,
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["challan"]["mixer_number"], "TM-1");
    assert_eq!(body["challan"]["quantity_m3"], 3.0);
    assert_eq!(body["challan"]["plant_name"], "Test");

    let outsider = identity(&db, "admin").await;
    let outsider_token =
        generate_token(outsider, "admin", "", None, &state.config.jwt_secret, 1).unwrap();
    assert_eq!(
        call(&app, &path, None, &outsider_token).await.0,
        StatusCode::FORBIDDEN
    );
}

#[sqlx::test]
async fn owner_business_summary_scopes_records_by_plant_period_and_role(db: PgPool) {
    let (state, app, _, plant, customer_token) = fixture(&db).await;
    let owner: Uuid = sqlx::query_scalar("SELECT owner_id FROM rmc_plants WHERE id=$1")
        .bind(plant)
        .fetch_one(&db)
        .await
        .unwrap();
    let owner_token =
        generate_token(owner, "owner", "", None, &state.config.jwt_secret, 1).unwrap();
    let other_id = identity(&db, "owner").await;
    let other = generate_token(other_id, "owner", "", None, &state.config.jwt_secret, 1).unwrap();

    let (today, last_month): (chrono::NaiveDate, chrono::NaiveDate) = sqlx::query_as(
        "SELECT today, (date_trunc('month', today::timestamp) - interval '1 month')::date
         FROM (SELECT (now() AT TIME ZONE 'Asia/Kolkata')::date AS today) clock",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    let invoice: Uuid = sqlx::query_scalar(
        "INSERT INTO plant_invoices (plant_id, invoice_number, invoice_date, subtotal_amount, tax_amount, total_amount)
         VALUES ($1,'TEST-BUSINESS-CURRENT',$2,1000,180,1180) RETURNING id",
    )
    .bind(plant)
    .bind(today)
    .fetch_one(&db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO plant_invoices (plant_id, invoice_number, invoice_date, subtotal_amount, tax_amount, total_amount, status)
         VALUES ($1,'TEST-BUSINESS-CANCELLED',$2,900,162,1062,'CANCELLED'),
                ($1,'TEST-BUSINESS-LAST',$3,2000,360,2360,'ISSUED')",
    )
    .bind(plant)
    .bind(today)
    .bind(last_month)
    .execute(&db)
    .await
    .unwrap();
    sqlx::query("INSERT INTO plant_payments (invoice_id, plant_id, amount, payment_date) VALUES ($1,$2,400,$3)")
        .bind(invoice)
        .bind(plant)
        .bind(today)
        .execute(&db)
        .await
        .unwrap();
    let supplier: Uuid = sqlx::query_scalar(
        "INSERT INTO plant_suppliers (plant_id, name) VALUES ($1,'Supplier') RETURNING id",
    )
    .bind(plant)
    .fetch_one(&db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO purchase_receipts (plant_id, supplier_id, receipt_number, receipt_date, total_amount)
         VALUES ($1,$2,'BUSINESS-RECEIPT',$3,590)",
    )
    .bind(plant)
    .bind(supplier)
    .bind(today)
    .execute(&db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO plant_expenses (plant_id, recorded_by, category, amount, expense_date)
         VALUES ($1,$2,'electricity',200,$3)",
    )
    .bind(plant)
    .bind(owner)
    .bind(today)
    .execute(&db)
    .await
    .unwrap();

    let path = format!("/api/owner/plants/{plant}/business-summary");
    let (status, current) = call(&app, &path, None, &owner_token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(current["invoices_issued"], 1);
    assert_eq!(current["invoiced_sales"], "1000.00");
    assert_eq!(current["invoice_balance"], "780.00");
    assert_eq!(current["purchase_receipts"], 1);
    assert_eq!(current["purchases_total"], "590.00");
    assert_eq!(current["customer_payments"], "400.00");
    assert_eq!(current["recorded_expenses"], "200.00");

    let (status, previous) = call(
        &app,
        &format!("{path}?period=last_month"),
        None,
        &owner_token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(previous["invoices_issued"], 1);
    assert_eq!(previous["invoiced_sales"], "2000.00");
    assert_eq!(previous["purchase_receipts"], 0);
    assert_eq!(previous["customer_payments"], "0");

    assert_eq!(
        call(&app, &path, None, &other).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(&app, &path, None, &customer_token).await.0,
        StatusCode::FORBIDDEN
    );
}
