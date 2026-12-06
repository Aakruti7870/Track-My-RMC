use axum::{
    async_trait,
    http::{
        header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE},
        HeaderValue, Method,
    },
};
use serde::Deserialize;
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::{
    env,
    io::{self, Read},
    net::SocketAddr,
    sync::Arc,
    time::Duration,
};
use tower_http::cors::CorsLayer;
use trackmyrmc_backend::{
    config::AppConfig,
    error::AppError,
    routes::{
        build_app_router,
        staff_module_permissions::{role_ceiling, ALL_KEYS},
    },
    services::otp_delivery::OtpDelivery,
    state::AppState,
};
use uuid::Uuid;

const ADMIN_EMAIL: &str = "plant-admin-stage@trackmyrmc.invalid";
const ADMIN_PHONE: &str = "919900112233";
const PLANT_A_ID: Uuid = Uuid::from_u128(0x00000000_0000_4000_8000_00000000a001);
const PLANT_B_ID: Uuid = Uuid::from_u128(0x00000000_0000_4000_8000_00000000b001);
const ORDER_A_ID: Uuid = Uuid::from_u128(0x00000000_0000_4000_8000_00000000a101);
const ORDER_B_ID: Uuid = Uuid::from_u128(0x00000000_0000_4000_8000_00000000b101);

#[derive(Deserialize)]
struct FixtureInput {
    capture_token: String,
    totp_secret: String,
}

struct LoopbackDelivery {
    capture_token: String,
    client: reqwest::Client,
}

#[async_trait]
impl OtpDelivery for LoopbackDelivery {
    fn validate(&self, channel: &str) -> Result<(), AppError> {
        if channel == "email" {
            Ok(())
        } else {
            Err(AppError::BadRequest(
                "Plant Admin browser fixture supports only email OTP".into(),
            ))
        }
    }

    async fn send(
        &self,
        channel: &str,
        destination: &str,
        otp: &str,
        _context: &str,
    ) -> Result<(), AppError> {
        self.validate(channel)?;
        if destination != ADMIN_EMAIL {
            return Err(AppError::Forbidden(
                "Destination outside Plant Admin fixture".into(),
            ));
        }
        let response = self
            .client
            .post("http://127.0.0.1:8302/capture")
            .bearer_auth(&self.capture_token)
            .json(&serde_json::json!({
                "channel": channel,
                "destination": destination,
                "otp": otp,
            }))
            .send()
            .await
            .map_err(|err| AppError::InternalError(format!("OTP sink unreachable: {err}")))?;
        if !response.status().is_success() {
            return Err(AppError::InternalError("OTP sink rejected capture".into()));
        }
        Ok(())
    }
}

fn verify_isolated_test_environment(config: &AppConfig) {
    assert_eq!(
        env::var("GITHUB_ACTIONS").ok().as_deref(),
        Some("true"),
        "GITHUB_ACTIONS=true required for browser fixture"
    );
    assert_eq!(config.environment, "test", "APP_ENV=test required");
    let url = config.database_url.as_str();
    let valid_user = url.starts_with("postgres://trackmyrmc_user:")
        || url.starts_with("postgresql://trackmyrmc_user:");
    let valid_host = url.contains("@127.0.0.1:") || url.contains("@localhost:");
    let valid_db =
        url.ends_with("/trackmyrmc_test") || url.ends_with("/trackmyrmc_plant_admin_test");
    assert!(
        valid_user && valid_host && valid_db,
        "Fixture requires loopback trackmyrmc_user /trackmyrmc_test or /trackmyrmc_plant_admin_test DATABASE_URL"
    );
}

async fn seed_plant_admin_fixture(
    db: &PgPool,
    config: &AppConfig,
    totp_secret: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    sqlx::migrate!("./migrations").run(db).await?;
    let mut tx = db.begin().await?;
    sqlx::raw_sql(
        "TRUNCATE users, rmc_plants, customer_sites, orders, order_loads, challans, \
         plant_materials, transit_mixers, plant_staff, plant_staff_module_permissions, \
         plant_rate_cards, plant_listing_requests, user_totp_credentials, otp_verifications, \
         audit_logs CASCADE",
    )
    .execute(&mut *tx)
    .await?;

    let owner_a: Uuid = sqlx::query_scalar(
        "INSERT INTO users(phone,hashed_password,full_name,role,is_active) \
         VALUES('919900000101','unused','Plant Owner A','plant_owner',TRUE) RETURNING id",
    )
    .fetch_one(&mut *tx)
    .await?;
    let owner_b: Uuid = sqlx::query_scalar(
        "INSERT INTO users(phone,hashed_password,full_name,role,is_active) \
         VALUES('919900000102','unused','Foreign Owner B','plant_owner',TRUE) RETURNING id",
    )
    .fetch_one(&mut *tx)
    .await?;
    let customer: Uuid = sqlx::query_scalar(
        "INSERT INTO users(phone,hashed_password,full_name,role,is_active) \
         VALUES('919900000103','unused','Fixture Buyer','customer',TRUE) RETURNING id",
    )
    .fetch_one(&mut *tx)
    .await?;
    let admin_id: Uuid = sqlx::query_scalar(
        "INSERT INTO users(phone,email,hashed_password,full_name,role,is_active) \
         VALUES($1,$2,'unused','Staging Plant Admin','admin',TRUE) RETURNING id",
    )
    .bind(ADMIN_PHONE)
    .bind(ADMIN_EMAIL)
    .fetch_one(&mut *tx)
    .await?;

    sqlx::query(
        "INSERT INTO rmc_plants(id,owner_id,name,code,latitude,longitude,address_line,city,state,pincode,contact_phone,is_active) \
         VALUES($1,$2,'Plant Admin Verification Plant','PAVP',19.076,72.877,'MIDC Plot A','Mumbai','MH','400001','919900000101',TRUE)",
    )
    .bind(PLANT_A_ID)
    .bind(owner_a)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO rmc_plants(id,owner_id,name,code,latitude,longitude,address_line,city,state,pincode,contact_phone,is_active) \
         VALUES($1,$2,'Foreign Tenant Plant','FTPB',18.520,73.856,'MIDC Plot B','Pune','MH','411001','919900000102',TRUE)",
    )
    .bind(PLANT_B_ID)
    .bind(owner_b)
    .execute(&mut *tx)
    .await?;

    sqlx::query(
        "INSERT INTO plant_listing_requests(name,address,lat,lng,status,plant_id) \
         VALUES('Plant Admin Verification Plant','MIDC Plot A',19.076,72.877,'APPROVED',$1), \
               ('Foreign Tenant Plant','MIDC Plot B',18.520,73.856,'APPROVED',$2)",
    )
    .bind(PLANT_A_ID)
    .bind(PLANT_B_ID)
    .execute(&mut *tx)
    .await?;

    sqlx::query(
        "INSERT INTO plant_rate_cards(plant_id,grade,rate_per_m3,active) VALUES($1,'M25',5000,TRUE),($2,'M25',5200,TRUE)",
    )
    .bind(PLANT_A_ID)
    .bind(PLANT_B_ID)
    .execute(&mut *tx)
    .await?;

    sqlx::query(
        "INSERT INTO plant_staff(plant_id,user_id,role,is_active,employment_status) \
         VALUES($1,$2,'admin',TRUE,'ACTIVE')",
    )
    .bind(PLANT_A_ID)
    .bind(admin_id)
    .execute(&mut *tx)
    .await?;

    let sealed_secret = config.totp_keyring.seal(admin_id, totp_secret)?;
    sqlx::query(
        "INSERT INTO user_totp_credentials(user_id,secret_key,is_enabled,backup_codes) \
         VALUES($1,$2,TRUE,ARRAY[]::text[])",
    )
    .bind(admin_id)
    .bind(sealed_secret)
    .execute(&mut *tx)
    .await?;

    for key in ALL_KEYS {
        let ceiling = role_ceiling("admin", key)
            .expect("admin role must define a module ceiling for every operational key");
        // Explicitly revoke 'expenses' so UI visibility + 403 backend rejection can be verified live.
        let (view, edit, create, export) = if key == "expenses" {
            (false, false, false, false)
        } else {
            (ceiling.view, ceiling.edit, ceiling.create, ceiling.export)
        };
        sqlx::query(
            "INSERT INTO plant_staff_module_permissions \
             (plant_id,user_id,module_key,can_view,can_edit,can_approve,can_create,can_export,updated_by) \
             VALUES($1,$2,$3,$4,$5,FALSE,$6,$7,$8)",
        )
        .bind(PLANT_A_ID)
        .bind(admin_id)
        .bind(key)
        .bind(view)
        .bind(edit)
        .bind(create)
        .bind(export)
        .bind(owner_a)
        .execute(&mut *tx)
        .await?;
    }

    let site_id: Uuid = sqlx::query_scalar(
        "INSERT INTO customer_sites(customer_id,name,address_line,city,state,pincode,latitude,longitude,contact_person,contact_phone) \
         VALUES($1,'Plant Admin Test Site','Site 101','Mumbai','MH','400001',19.076,72.877,'Buyer','919900000103') RETURNING id",
    )
    .bind(customer)
    .fetch_one(&mut *tx)
    .await?;

    sqlx::query(
        "INSERT INTO orders(id,order_number,customer_id,plant_id,site_id,concrete_grade,total_quantity_m3,delivery_date,delivery_time_slot,total_amount,status) \
         VALUES($1,'ORD-PA-001',$2,$3,$4,'M25',6,CURRENT_DATE,'10:00',30000,'confirmed'), \
               ($5,'ORD-PB-002',$2,$6,$4,'M25',6,CURRENT_DATE,'11:00',31200,'confirmed')",
    )
    .bind(ORDER_A_ID)
    .bind(customer)
    .bind(PLANT_A_ID)
    .bind(site_id)
    .bind(ORDER_B_ID)
    .bind(PLANT_B_ID)
    .execute(&mut *tx)
    .await?;

    sqlx::query(
        "INSERT INTO order_loads(order_id,load_number,quantity_m3,status) VALUES($1,1,6,'planned'),($2,1,6,'planned')",
    )
    .bind(ORDER_A_ID)
    .bind(ORDER_B_ID)
    .execute(&mut *tx)
    .await?;

    sqlx::query(
        "INSERT INTO transit_mixers(plant_id,registration_number,capacity_m3,status) \
         VALUES($1,'MH01PA1001',6,'idle'),($2,'MH02PB2002',6,'idle')",
    )
    .bind(PLANT_A_ID)
    .bind(PLANT_B_ID)
    .execute(&mut *tx)
    .await?;

    sqlx::query(
        "INSERT INTO plant_materials(plant_id,name,material_type,unit,current_stock,minimum_stock) \
         VALUES($1,'OPC 53 Cement','cement','kg',1500,250),($2,'Foreign Cement','cement','kg',900,100)",
    )
    .bind(PLANT_A_ID)
    .bind(PLANT_B_ID)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = AppConfig::from_env().map_err(|err| format!("Invalid test config: {err}"))?;
    verify_isolated_test_environment(&config);

    let mut raw_stdin = String::new();
    io::stdin().read_to_string(&mut raw_stdin)?;
    let input: FixtureInput = serde_json::from_str(&raw_stdin)?;
    assert!(
        input.capture_token.len() >= 32,
        "capture_token must be at least 32 characters"
    );
    assert!(
        input.totp_secret.len() >= 16
            && input
                .totp_secret
                .bytes()
                .all(|b| matches!(b, b'A'..=b'Z' | b'2'..=b'7')),
        "totp_secret must be valid uppercase base32"
    );

    let db = PgPoolOptions::new()
        .max_connections(16)
        .acquire_timeout(Duration::from_secs(10))
        .connect(&config.database_url)
        .await?;
    seed_plant_admin_fixture(&db, &config, &input.totp_secret).await?;

    let mut state = AppState::new(db, config);
    state.otp_delivery = Arc::new(LoopbackDelivery {
        capture_token: input.capture_token,
        client: reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .build()?,
    });

    let cors = CorsLayer::new()
        .allow_origin("http://127.0.0.1:8081".parse::<HeaderValue>()?)
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers([ACCEPT, AUTHORIZATION, CONTENT_TYPE])
        .allow_credentials(true);

    let app = build_app_router(state).layer(cors);
    let addr = SocketAddr::from(([127, 0, 0, 1], 8301));
    let listener = tokio::net::TcpListener::bind(addr).await?;
    eprintln!("CI-FIXTURE: ready plant_admin port=8301");
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await?;
    Ok(())
}
