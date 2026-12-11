//! Database-backed registration intake contract; no live Meta messages.
use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use serde_json::{json, Value};
use sqlx::PgPool;
use tower::ServiceExt;
use trackmyrmc_backend::{config::AppConfig, routes::build_app_router, state::AppState};
use uuid::Uuid;

fn app(db: PgPool) -> Router {
    build_app_router(AppState::new(
        db,
        AppConfig {
            database_url: String::new(),
            jwt_secret: "owner-registration-test-secret".repeat(4),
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
            otp_pepper: "owner-registration-test-pepper".repeat(5),
            totp_keyring: trackmyrmc_backend::auth::totp_storage::TotpKeyring::for_test_fixtures(),
            otp_expiration_minutes: 5,
            otp_cooldown_seconds: 60,
            otp_max_verification_attempts: 3,
            play_signing_sha256: None,
            play_review_access_code: None,
            google_places_api_key: None,
        },
    ))
}

async fn post(app: &Router, payload: Value) -> (StatusCode, Value) {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/plant-owner-registration/requests")
                .header("Content-Type", "application/json")
                .body(Body::from(payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 100_000).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap())
}

#[sqlx::test]
async fn registering_creates_one_pending_lead_and_admin_notice(db: PgPool) {
    let admin: Uuid = sqlx::query_scalar(
        "INSERT INTO users(phone,full_name,role,hashed_password,is_active)
         VALUES($1,'Central Admin Test','central_admin','test-only',TRUE)
         RETURNING id",
    )
    .bind(format!("91{}", &Uuid::new_v4().simple().to_string()[..10]))
    .fetch_one(&db)
    .await
    .unwrap();
    let app = app(db.clone());
    let payload = json!({
        "owner_name": "Plant Applicant",
        "business_name": "Applicant RMC Private Limited",
        "business_address": "Sample test road, Panvel, Maharashtra",
        "email": "Owner@Example.COM",
        "whatsapp_number": "+91 98765 43210"
    });

    let (status, result) = post(&app, payload.clone()).await;
    assert_eq!(status, StatusCode::OK, "{result}");
    assert_eq!(result["status"], "PENDING");
    assert_eq!(result["whatsapp_alert"], "QUEUED");
    assert!(result["request_id"]
        .as_str()
        .unwrap()
        .starts_with("TMRMC-REG-"));

    let saved: (String, String, String) = sqlx::query_as(
        "SELECT status,email,alert_status FROM plant_owner_registration_requests
         WHERE request_number=$1",
    )
    .bind(result["request_id"].as_str().unwrap())
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(saved.0, "PENDING");
    assert_eq!(saved.1, "owner@example.com");
    assert_eq!(saved.2, "PENDING");

    let notices: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM notifications
         WHERE user_id=$1 AND notification_type='plant_owner_registration'",
    )
    .bind(admin)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(notices, 1);

    let (second_status, _) = post(&app, payload).await;
    assert_eq!(second_status, StatusCode::CONFLICT);
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM plant_owner_registration_requests")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(count, 1);

    let active_owners: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM users WHERE role IN ('owner','plant_owner')
         AND LOWER(email)='owner@example.com'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(active_owners, 0);
}

#[sqlx::test]
async fn invalid_registration_never_persists(db: PgPool) {
    let app = app(db.clone());
    let (status, _) = post(
        &app,
        json!({
            "owner_name": "X", "business_name": "Business",
            "business_address": "Some road", "email": "not-email",
            "whatsapp_number": "123"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM plant_owner_registration_requests")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

async fn lifecycle_get(app: &Router, user: Uuid, role: &str) -> (StatusCode, Value) {
    let token = trackmyrmc_backend::auth::jwt::generate_token(
        user,
        role,
        "910000000000",
        None,
        &"owner-registration-test-secret".repeat(4),
        1,
    )
    .unwrap();
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/plant-plans/lifecycle")
                .header("Authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    if status == StatusCode::OK {
        assert_eq!(
            response
                .headers()
                .get("cache-control")
                .unwrap()
                .to_str()
                .unwrap(),
            "no-store"
        );
    }
    let bytes = to_bytes(response.into_body(), 100_000).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap())
}

#[sqlx::test]
async fn subscription_lifecycle_is_tenant_scoped_and_preserves_expired_history(db: PgPool) {
    async fn user(db: &PgPool, phone: &str, role: &str) -> Uuid {
        sqlx::query_scalar(
            "INSERT INTO users(phone,full_name,role,hashed_password,is_active)
            VALUES($1,'Billing Fixture',$2,'test-only',TRUE) RETURNING id",
        )
        .bind(phone)
        .bind(role)
        .fetch_one(db)
        .await
        .unwrap()
    }
    async fn plant(db: &PgPool, owner: Uuid, code: &str) -> Uuid {
        sqlx::query_scalar("INSERT INTO rmc_plants(owner_id,name,code,latitude,longitude,address_line,city,state,pincode,contact_phone,is_active)
            VALUES($1,$2,$2,19,73,'Fixture','Panvel','MH','410206','9000000000',TRUE) RETURNING id")
            .bind(owner).bind(code).fetch_one(db).await.unwrap()
    }
    let owner = user(&db, "919000000001", "owner").await;
    let outsider = user(&db, "919000000002", "owner").await;
    let staff = user(&db, "919000000003", "accountant").await;
    let driver = user(&db, "919000000004", "driver").await;
    let customer = user(&db, "919000000005", "customer").await;
    let a = plant(&db, owner, "BILL-A").await;
    let b = plant(&db, owner, "BILL-B").await;
    let c = plant(&db, outsider, "BILL-C").await;
    sqlx::query(
        "INSERT INTO plant_staff(plant_id,user_id,role,is_active,employment_status)
        VALUES($1,$2,'accountant',TRUE,'ACTIVE')",
    )
    .bind(a)
    .bind(staff)
    .execute(&db)
    .await
    .unwrap();
    let sku: Uuid = sqlx::query_scalar(
        "INSERT INTO plant_subscription_plans(plan_code,name,monthly_price)
        VALUES('TEST-MONTH','Fixture Monthly',100) RETURNING id",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    sqlx::query("INSERT INTO plant_plan_subscriptions(plant_id,plan_id,status,current_period_start,current_period_end)
        VALUES($1,$3,'ACTIVE',NOW()-INTERVAL '1 day',NOW()+INTERVAL '2 days'),
              ($2,$3,'ACTIVE',NOW()-INTERVAL '40 days',NOW()-INTERVAL '10 days')")
        .bind(a).bind(b).bind(sku).execute(&db).await.unwrap();
    let app = app(db.clone());
    let (status, own) = lifecycle_get(&app, owner, "owner").await;
    assert_eq!(status, StatusCode::OK, "{own}");
    let plants = own["plants"].as_array().unwrap();
    assert_eq!(plants.len(), 2);
    assert_eq!(plants[0]["plant_id"], a.to_string());
    assert_eq!(plants[0]["subscription"]["status"], "ACTIVE");
    assert_eq!(plants[0]["subscription"]["days_remaining"], 2);
    assert_eq!(plants[1]["plant_id"], b.to_string());
    assert_eq!(plants[1]["subscription"]["status"], "EXPIRED");
    assert_eq!(plants[1]["subscription"]["days_remaining"], 0);
    assert_eq!(own["checkout_available"], false);

    let (status, assigned) = lifecycle_get(&app, staff, "accountant").await;
    assert_eq!(status, StatusCode::OK, "{assigned}");
    assert_eq!(assigned["plants"].as_array().unwrap().len(), 1);
    assert_eq!(assigned["plants"][0]["plant_id"], a.to_string());
    let (status, foreign) = lifecycle_get(&app, outsider, "owner").await;
    assert_eq!(status, StatusCode::OK, "{foreign}");
    assert_eq!(foreign["plants"].as_array().unwrap().len(), 1);
    assert_eq!(foreign["plants"][0]["plant_id"], c.to_string());
    assert!(foreign["plants"][0]["subscription"].is_null());

    assert_eq!(
        lifecycle_get(&app, driver, "driver").await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        lifecycle_get(&app, customer, "customer").await.0,
        StatusCode::FORBIDDEN
    );
    let retained: bool = sqlx::query_scalar("SELECT is_active FROM rmc_plants WHERE id=$1")
        .bind(b)
        .fetch_one(&db)
        .await
        .unwrap();
    assert!(retained);
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM plant_plan_subscriptions")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(count, 2);

    // Synthetic paid records exercise the internal cycle recorder only;
    // they are not evidence of actual provider verification or activation.
    let mut payments = Vec::new();
    for index in 0..5 {
        let payment: Uuid = sqlx::query_scalar(
            "INSERT INTO plant_plan_payments(plant_id,order_number,amount,payment_status,paid_at)
             VALUES($1,$2,499,'PAID',NOW()) RETURNING id",
        )
        .bind(a)
        .bind(format!("cycle-test-{index}"))
        .fetch_one(&db)
        .await
        .unwrap();
        payments.push(payment);
    }
    async fn record(
        db: &PgPool,
        plant: Uuid,
        days: i32,
        payment: Uuid,
    ) -> Result<i64, sqlx::Error> {
        sqlx::query_scalar("SELECT record_verified_plant_promotion_cycle($1,$2,$3)")
            .bind(plant)
            .bind(days)
            .bind(payment)
            .fetch_one(db)
            .await
    }
    assert_eq!(record(&db, a, 15, payments[0]).await.unwrap(), 1);
    assert_eq!(record(&db, a, 15, payments[0]).await.unwrap(), 1);
    assert!(record(&db, a, 15, payments[1]).await.is_err());
    assert!(record(&db, b, 7, payments[1]).await.is_err());
    assert!(record(&db, a, 10, payments[1]).await.is_err());
    let (_, own) = lifecycle_get(&app, owner, "owner").await;
    let (_, assigned) = lifecycle_get(&app, staff, "accountant").await;
    let first_cycle = &own["plants"][0]["promotion_cycle"];
    assert_eq!(first_cycle["cycle_number"], 1);
    assert_eq!(first_cycle["used_days"], json!([15]));
    assert_eq!(first_cycle["available_days"], json!([7, 30]));
    assert_eq!(&assigned["plants"][0]["promotion_cycle"], first_cycle);
    assert_eq!(
        own["plants"][1]["promotion_cycle"]["available_days"],
        json!([7, 15, 30])
    );

    assert_eq!(record(&db, a, 30, payments[2]).await.unwrap(), 1);
    assert_eq!(record(&db, a, 7, payments[3]).await.unwrap(), 1);
    let (_, reset) = lifecycle_get(&app, staff, "accountant").await;
    assert_eq!(reset["plants"][0]["promotion_cycle"]["cycle_number"], 2);
    assert_eq!(
        reset["plants"][0]["promotion_cycle"]["used_days"],
        json!([])
    );
    assert_eq!(
        reset["plants"][0]["promotion_cycle"]["available_days"],
        json!([7, 15, 30])
    );
    assert_eq!(record(&db, a, 7, payments[4]).await.unwrap(), 2);
    // Replay of an old successful payment must never consume a new cycle slot.
    assert_eq!(record(&db, a, 15, payments[0]).await.unwrap(), 1);
    let (_, next) = lifecycle_get(&app, owner, "owner").await;
    assert_eq!(
        next["plants"][0]["promotion_cycle"]["used_days"],
        json!([7])
    );
    assert_eq!(
        next["plants"][0]["promotion_cycle"]["available_days"],
        json!([15, 30])
    );
}

#[sqlx::test]
async fn commercial_catalog_contains_only_paid_plans_and_annual_multi_role(db: PgPool) {
    let app = app(db);
    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/plant-plans/launch-catalog")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = to_bytes(response.into_body(), 100_000).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body["checkout_available"], false);
    let plans = body["plans"].as_array().unwrap();
    assert_eq!(plans.len(), 4);
    let prices: Vec<i64> = plans
        .iter()
        .map(|p| p["amount_minor"].as_i64().unwrap())
        .collect();
    assert_eq!(prices, vec![999900, 2599900, 4499900, 7999900]);
    let expected = [
        (1_i64, 0_i64, 0_i64),
        (3, 399800, 13),
        (6, 1499500, 24),
        (12, 3998900, 33),
    ];
    for (plan, (months, savings, percent)) in plans.iter().zip(expected) {
        assert_eq!(plan["months"], months);
        assert_eq!(plan["days"], 0);
        assert_eq!(plan["monthly_reference_minor"], 999900 * months);
        assert_eq!(plan["savings_minor"], savings);
        assert_eq!(plan["savings_percent"], percent);
    }
    for plan in plans {
        assert_eq!(
            plan["multi_role_accounts"],
            if plan["sku"] == "ENTERPRISE_12M" {
                3
            } else {
                0
            }
        );
    }
    assert_eq!(body["promotions"].as_array().unwrap().len(), 3);
}
