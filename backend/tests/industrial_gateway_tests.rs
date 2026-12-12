use axum::{
    body::{to_bytes, Body},
    http::{Method, Request, StatusCode},
    Router,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tower::ServiceExt;
use trackmyrmc_backend::{
    config::AppConfig, routes::build_app_router, state::AppState,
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
async fn gateway_replay_revocation_and_commissioning_scope(db: PgPool) {
    let state = test_state(db.clone());
    let app = build_app_router(state.clone());
    let owner = seed_user(&db, "plant_owner", "Gateway owner").await;
    let plant = seed_plant(&db, owner, "GATEWAY").await;
    sqlx::query(
        "INSERT INTO plant_integration_requests(plant_id,category,owner_id,status)
         VALUES($1,'batch',$2,'APPROVED')",
    )
    .bind(plant)
    .bind(owner)
    .execute(&db)
    .await
    .unwrap();
    let device = Uuid::new_v4();
    let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let digest = Sha256::digest(token.as_bytes()).to_vec();
    sqlx::query(
        "INSERT INTO industrial_devices(id,plant_id,category,commissioning_revision,model,firmware,
         interface_name,source_mode,credential_digest,created_by,expires_at)
         VALUES($1,$2,'batch',1,'synthetic','1','fixture','SIMULATED',$3,$4,now()+interval '1 day')",
    )
    .bind(device)
    .bind(plant)
    .bind(digest)
    .bind(owner)
    .execute(&db)
    .await
    .unwrap();
    let path = format!("/api/integrations/v1/devices/{device}/events");
    let event = json!({
        "event_id":Uuid::new_v4(),"observed_at":chrono::Utc::now(),
        "payload":{"kind":"batch","batch_id":null,
            "materials":[{"code":"cement","unit":"kg","quantity":"301"}]}
    });
    let (status, _) = call_api(&app, Method::POST, &path, "invalid", Some(event.clone())).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, value) = call_api(&app, Method::POST, &path, &token, Some(event.clone())).await;
    assert_eq!(status, StatusCode::OK, "{value}");
    assert_eq!(value["duplicate"], false);
    let (status, value) = call_api(&app, Method::POST, &path, &token, Some(event.clone())).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(value["duplicate"], true);
    let mut changed = event.clone();
    changed["payload"]["materials"][0]["quantity"] = json!("302");
    let (status, _) = call_api(&app, Method::POST, &path, &token, Some(changed)).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM industrial_observations")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(count, 1);
    sqlx::query(
        "UPDATE plant_integration_requests SET status='SUSPENDED',revision=2 WHERE plant_id=$1",
    )
    .bind(plant)
    .execute(&db)
    .await
    .unwrap();
    let (status, _) = call_api(&app, Method::POST, &path, &token, Some(event)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
