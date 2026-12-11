//! Commercial SaaS checkout acceptance harness, isolated from physical RMC payments.
//! Sandbox only, explicitly allowlisted staging plant. Never creates live entitlements.
use super::{
    cashfree_sandbox,
    plant_plans_routes::{read_catalog, CommercialCatalog},
};
use crate::{auth::AuthUser, error::AppError, state::AppState};
use axum::{
    body::Bytes,
    extract::{Path, State},
    http::HeaderMap,
    response::IntoResponse,
    Json,
};
use bigdecimal::BigDecimal;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;
use uuid::Uuid;

const API: &str = "https://sandbox.cashfree.com/pg";
const VERSION: &str = "2025-01-01";
const TERMS: &str = "commercial-sandbox-v1";

fn configured(state: &AppState) -> Result<(String, String, Uuid), AppError> {
    if state.config.environment.eq_ignore_ascii_case("production")
        || std::env::var("COMMERCIAL_CASHFREE_SANDBOX_ENABLED")
            .ok()
            .as_deref()
            != Some("true")
    {
        return Err(AppError::Conflict(
            "Commercial payment sandbox is disabled".into(),
        ));
    }
    let (id, secret) = cashfree_sandbox::enabled()?;
    let plant = std::env::var("COMMERCIAL_CASHFREE_SANDBOX_PLANT_ID")
        .ok()
        .and_then(|v| v.parse::<Uuid>().ok())
        .ok_or_else(|| AppError::Conflict("A dedicated staging plant is required".into()))?;
    Ok((id, secret, plant))
}

fn role_allowed(role: &str) -> bool {
    matches!(role, "owner" | "plant_owner" | "admin")
        || super::staff_lifecycle::ROLES.contains(&role)
}

fn amount_matches(value: &Value, minor: i64) -> bool {
    value.is_number()
        && value
            .to_string()
            .parse::<BigDecimal>()
            .ok()
            .is_some_and(|n| n * BigDecimal::from(100) == minor)
}

fn order_matches(value: &Value, gateway: &str, minor: i64) -> bool {
    value["order_id"].as_str() == Some(gateway)
        && value["order_currency"].as_str() == Some("INR")
        && amount_matches(&value["order_amount"], minor)
}

fn successful_payment(value: &Value, gateway: &str, minor: i64) -> Option<String> {
    if value["order_id"].as_str() != Some(gateway)
        || value["payment_status"].as_str() != Some("SUCCESS")
        || value["payment_currency"].as_str() != Some("INR")
        || !amount_matches(&value["payment_amount"], minor)
    {
        return None;
    }
    let id = &value["cf_payment_id"];
    let id = id
        .as_str()
        .map(str::to_owned)
        .or_else(|| id.as_u64().map(|n| n.to_string()))?;
    (!id.is_empty() && id.len() <= 100 && id.bytes().all(|b| b.is_ascii_digit())).then_some(id)
}

async fn fetch(
    keys: &(String, String, Uuid),
    gateway: &str,
    suffix: &str,
) -> Result<Value, AppError> {
    let response = cashfree_sandbox::http()?
        .get(format!("{API}/orders/{gateway}{suffix}"))
        .header("x-client-id", &keys.0)
        .header("x-client-secret", &keys.1)
        .header("x-api-version", VERSION)
        .send()
        .await
        .map_err(|_| AppError::Conflict("Cashfree verification unavailable; check again".into()))?;
    if !response.status().is_success() {
        return Err(AppError::Conflict(
            "Cashfree could not verify this order".into(),
        ));
    }
    response
        .json()
        .await
        .map_err(|_| AppError::Conflict("Invalid Cashfree response".into()))
}

/// Only a dedicated authorized test plant gets the web checkout capability.
pub async fn context(
    State(state): State<AppState>,
    user: AuthUser,
    Path(plant): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    let keys = configured(&state)?;
    if !role_allowed(&user.role) || plant != keys.2 {
        return Err(AppError::NotFound("Sandbox checkout unavailable".into()));
    }
    let allowed: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM rmc_plants p JOIN users u ON u.id=$2
        WHERE p.id=$1 AND p.is_active AND u.is_active AND u.role=$3
          AND NOT EXISTS(SELECT 1 FROM play_review_fixtures f WHERE f.plant_id=p.id OR f.user_id=u.id)
          AND (($3 IN ('owner','plant_owner') AND p.owner_id=u.id) OR EXISTS(
            SELECT 1 FROM plant_staff ps WHERE ps.plant_id=p.id AND ps.user_id=u.id
            AND ps.role=$3 AND ps.is_active AND ps.removed_at IS NULL AND ps.employment_status='ACTIVE')))")
        .bind(plant).bind(user.user_id).bind(&user.role).fetch_one(&state.db).await?;
    if !allowed {
        return Err(AppError::NotFound("Sandbox checkout unavailable".into()));
    }
    let pending: Option<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',id,'sku',sku,'request_key',request_key,
        'status',status,'amount_minor',amount_minor,'catalog_version',catalog_version) FROM commercial_cashfree_sandbox_orders
        WHERE plant_id=$1 AND payer_id=$2 AND status IN ('PENDING','REVIEW') LIMIT 1",
    )
    .bind(plant)
    .bind(user.user_id)
    .fetch_optional(&state.db)
    .await?;
    let other_pending: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM commercial_cashfree_sandbox_orders
        WHERE plant_id=$1 AND payer_id<>$2 AND status IN ('PENDING','REVIEW'))",
    )
    .bind(plant)
    .bind(user.user_id)
    .fetch_one(&state.db)
    .await?;
    let recent: Vec<Value> = sqlx::query_scalar("SELECT jsonb_build_object('id',o.id,'sku',o.sku,'amount_minor',o.amount_minor,
        'status',o.status,'receipt_number',r.receipt_number,'email_status',r.email_status)
        FROM commercial_cashfree_sandbox_orders o LEFT JOIN commercial_cashfree_sandbox_receipts r ON r.order_id=o.id
        WHERE o.plant_id=$1 AND o.payer_id=$2 AND o.status='VERIFIED' ORDER BY o.verified_at DESC LIMIT 10")
        .bind(plant).bind(user.user_id).fetch_all(&state.db).await?;
    let cycle: Value = sqlx::query_scalar("SELECT commercial_sandbox_cycle($1)")
        .bind(plant)
        .fetch_one(&state.db)
        .await?;
    let periods: Vec<Value> = sqlx::query_scalar("SELECT jsonb_build_object(
        'sku',sku,'starts_at',starts_at,'ends_at',ends_at,
        'status',CASE WHEN starts_at>NOW() THEN 'SCHEDULED' WHEN ends_at<=NOW() THEN 'EXPIRED' ELSE 'ACTIVE' END,
        'cycle_number',cycle_number,'promotion_days',promotion_days,
        'multi_role_accounts',multi_role_accounts)
        FROM commercial_sandbox_entitlements WHERE plant_id=$1
        ORDER BY ends_at DESC,order_id LIMIT 30")
        .bind(plant).fetch_all(&state.db).await?;
    let catalog = read_catalog(&state).await?;
    let packages: Vec<Value> = [
        ("ESSENTIAL_1M", "Essential Monthly"),
        ("PROFESSIONAL_3M", "Professional Quarterly"),
        ("BUSINESS_6M", "Business Plus"),
        ("ENTERPRISE_12M", "Enterprise 360 Annual"),
        ("PROMOTION_7D", "Visibility Boost — 7 days"),
        ("PROMOTION_15D", "Growth Boost — 15 days"),
        ("PROMOTION_30D", "Maximum Reach — 30 days"),
    ]
    .into_iter()
    .map(|(sku, name)| json!({"sku":sku,"name":name,"amount_minor":catalog.price(sku)}))
    .collect();
    Ok((
        crate::auth::NO_STORE,
        Json(json!({"environment":"sandbox","terms_version":TERMS,
        "plant_id":plant,"packages":packages,"pending":pending,"other_pending":other_pending,"recent":recent,
        "catalog_version":catalog.version,"test_cycle":cycle,"test_periods":periods,
        "terms_text":"Test mode only. No real funds, tax invoice, promotion or subscription access. Use Cashfree test payment details. Test receipts may be emailed only to the configured test mailbox. Do not enter real card or bank information."})),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Checkout {
    plant_id: Uuid,
    sku: String,
    idempotency_key: String,
    terms_version: String,
    catalog_version: i64,
    accepted: bool,
}

pub async fn checkout(
    State(state): State<AppState>,
    user: AuthUser,
    Json(input): Json<Checkout>,
) -> Result<impl IntoResponse, AppError> {
    let keys = configured(&state)?;
    if !role_allowed(&user.role) || input.plant_id != keys.2 {
        return Err(AppError::Forbidden("Sandbox plant access denied".into()));
    }
    if !input.accepted || input.terms_version != TERMS {
        return Err(AppError::BadRequest(
            "Accept the current sandbox test terms".into(),
        ));
    }
    cashfree_sandbox::ensure_key(&input.idempotency_key)?;
    let mut tx = state.db.begin().await?;
    // Serialize a new quote with catalog publication; an existing order can
    // resume using its original immutable version even after a price change.
    sqlx::query("SELECT pg_advisory_xact_lock(184,20261211)")
        .execute(&mut *tx)
        .await?;
    let catalog: CommercialCatalog =
        sqlx::query_as("SELECT version,prices FROM commercial_catalog_versions WHERE version=$1")
            .bind(input.catalog_version)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| AppError::Conflict("Unknown catalog version; refresh pricing".into()))?;
    let current_version: i64 =
        sqlx::query_scalar("SELECT MAX(version) FROM commercial_catalog_versions")
            .fetch_one(&mut *tx)
            .await?;
    let existing_version: Option<i64> = sqlx::query_scalar(
        "SELECT catalog_version FROM commercial_cashfree_sandbox_orders
         WHERE payer_id=$1 AND request_key=$2 AND plant_id=$3 AND sku=$4",
    )
    .bind(user.user_id)
    .bind(&input.idempotency_key)
    .bind(input.plant_id)
    .bind(&input.sku)
    .fetch_optional(&mut *tx)
    .await?;
    if existing_version != Some(catalog.version) && current_version != catalog.version {
        return Err(AppError::Conflict(
            "Pricing changed. Refresh the current catalog.".into(),
        ));
    }
    let minor = catalog
        .price(&input.sku)
        .ok_or_else(|| AppError::BadRequest("Unknown commercial SKU".into()))?;
    // Scope to exact active membership, never the first plant or a reviewer fixture.
    let plant = sqlx::query("SELECT p.name,u.email,u.phone FROM rmc_plants p JOIN users u ON u.id=$2
        WHERE p.id=$1 AND p.is_active AND u.is_active AND u.role=$3
          AND NOT EXISTS(SELECT 1 FROM play_review_fixtures f WHERE f.plant_id=p.id OR f.user_id=u.id)
          AND (($3 IN ('owner','plant_owner') AND p.owner_id=u.id) OR EXISTS(
            SELECT 1 FROM plant_staff ps WHERE ps.plant_id=p.id AND ps.user_id=u.id
              AND ps.role=$3 AND ps.is_active AND ps.removed_at IS NULL AND ps.employment_status='ACTIVE'))
        FOR UPDATE OF p")
        .bind(input.plant_id).bind(user.user_id).bind(&user.role)
        .fetch_optional(&mut *tx).await?.ok_or_else(|| AppError::Forbidden("Sandbox plant access denied".into()))?;
    let name: String = plant.get("name");
    let email = plant
        .get::<Option<String>, _>("email")
        .filter(|v| !v.is_empty())
        .ok_or_else(|| AppError::Conflict("A billing email is required".into()))?;
    let phone: String = plant.get("phone");
    let new_id = Uuid::new_v4();
    let gateway = format!("trmc_saas_test_{}", new_id.simple());
    sqlx::query("INSERT INTO commercial_cashfree_sandbox_orders
        (id,plant_id,payer_id,request_key,gateway_order_id,sku,amount_minor,terms_version,business_name,billing_email,catalog_version)
        VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)
        ON CONFLICT(payer_id,request_key) DO NOTHING")
        .bind(new_id).bind(input.plant_id).bind(user.user_id).bind(&input.idempotency_key)
        .bind(gateway).bind(&input.sku).bind(minor).bind(TERMS).bind(name).bind(&email).bind(catalog.version)
        .execute(&mut *tx).await.map_err(|e| {
            if e.as_database_error().is_some_and(|d| d.code().as_deref() == Some("23514")) {
                AppError::Conflict("This test promotion package has already been used in the current cycle".into())
            } else if e.as_database_error().is_some_and(|d| d.is_unique_violation()) {
                AppError::Conflict("A plant checkout is pending; reconcile it before retrying".into())
            } else { e.into() }
        })?;
    tx.commit().await?;
    // Commit order identity before contacting provider; same request key always resumes it.
    let mut tx = state.db.begin().await?;
    let row = sqlx::query("SELECT * FROM commercial_cashfree_sandbox_orders WHERE payer_id=$1 AND request_key=$2 FOR UPDATE")
        .bind(user.user_id).bind(&input.idempotency_key).fetch_one(&mut *tx).await?;
    if row.get::<Uuid, _>("plant_id") != input.plant_id
        || row.get::<String, _>("sku") != input.sku
        || row.get::<i64, _>("catalog_version") != catalog.version
        || row.get::<i64, _>("amount_minor") != minor
        || row.get::<String, _>("terms_version") != TERMS
        || row.get::<String, _>("status") != "PENDING"
    {
        return Err(AppError::Conflict(
            "Checkout identity changed or is no longer pending".into(),
        ));
    }
    let id: Uuid = row.get("id");
    let gateway: String = row.get("gateway_order_id");
    let session: String = if let Some(session) = row.get::<Option<String>, _>("session_id") {
        session
    } else {
        let response = cashfree_sandbox::http()?.post(format!("{API}/orders"))
            .header("x-client-id", &keys.0).header("x-client-secret", &keys.1)
            .header("x-api-version", VERSION).header("x-idempotency-key", id.to_string())
            .json(&json!({
                "order_id":gateway, "order_amount": minor as f64 / 100.0, "order_currency":"INR",
                "customer_details":{"customer_id":user.user_id.to_string(),"customer_phone":phone,"customer_email":row.get::<String,_>("billing_email")}
            })).send().await.map_err(|_| AppError::Conflict("Cashfree unavailable; retry with the same key".into()))?;
        if !response.status().is_success() {
            return Err(AppError::Conflict(
                "Cashfree rejected the sandbox order".into(),
            ));
        }
        let value: Value = response
            .json()
            .await
            .map_err(|_| AppError::Conflict("Invalid checkout response".into()))?;
        if !order_matches(&value, &gateway, minor) {
            return Err(AppError::Conflict("Cashfree order mismatch".into()));
        }
        let session = value["payment_session_id"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 2048)
            .ok_or_else(|| AppError::Conflict("No payment session returned".into()))?
            .to_owned();
        sqlx::query("UPDATE commercial_cashfree_sandbox_orders SET session_id=$2 WHERE id=$1")
            .bind(id)
            .bind(&session)
            .execute(&mut *tx)
            .await?;
        session
    };
    tx.commit().await?;
    Ok((
        crate::auth::NO_STORE,
        Json(
            json!({"id":id,"gateway_order_id":gateway,"payment_session_id":session,"amount_minor":minor,
        "environment":"sandbox","status":"PENDING","entitlement_activated":false}),
        ),
    ))
}

async fn reconcile(
    state: &AppState,
    id: Uuid,
    keys: &(String, String, Uuid),
) -> Result<Value, AppError> {
    let row =
        sqlx::query("SELECT * FROM commercial_cashfree_sandbox_orders WHERE id=$1 AND plant_id=$2")
            .bind(id)
            .bind(keys.2)
            .fetch_optional(&state.db)
            .await?
            .ok_or_else(|| AppError::NotFound("Order not found".into()))?;
    let gateway: String = row.get("gateway_order_id");
    let minor: i64 = row.get("amount_minor");
    let initial: String = row.get("status");
    if initial != "VERIFIED" {
        let order = fetch(keys, &gateway, "").await?;
        if !order_matches(&order, &gateway, minor) {
            return Err(AppError::Conflict(
                "Provider order identity or amount mismatch".into(),
            ));
        }
        let paid = order["order_status"].as_str() == Some("PAID");
        let mut payment_id = None;
        if paid {
            let payments = fetch(keys, &gateway, "/payments").await?;
            let mut matched: Vec<_> = payments
                .as_array()
                .ok_or_else(|| AppError::Conflict("Payment list missing".into()))?
                .iter()
                .filter_map(|p| successful_payment(p, &gateway, minor))
                .collect();
            matched.sort();
            matched.dedup();
            if matched.len() != 1 {
                return Err(AppError::Conflict(
                    "Expected exactly one matching successful payment; reconcile manually".into(),
                ));
            }
            payment_id = matched.pop();
        }
        let mut tx = state.db.begin().await?;
        // Match the checkout lock order: plant first, then payment intent.
        sqlx::query("SELECT id FROM rmc_plants WHERE id=$1 FOR UPDATE")
            .bind(keys.2)
            .execute(&mut *tx)
            .await?;
        let locked = sqlx::query("SELECT status,business_name,billing_email,sku,terms_version,catalog_version FROM commercial_cashfree_sandbox_orders WHERE id=$1 FOR UPDATE")
            .bind(id).fetch_one(&mut *tx).await?;
        if locked.get::<String, _>("status") != "VERIFIED" {
            if let Some(payment) = payment_id {
                let mut receipt = json!({"document_type":"SANDBOX_TEST_RECEIPT","seller":"TrackMyRMC (test only)",
                    "business_name":locked.get::<String,_>("business_name"),"billing_email":locked.get::<String,_>("billing_email"),
                    "sku":locked.get::<String,_>("sku"),"order_id":gateway,"payment_id":payment,
                    "currency":"INR","total_minor":minor,"terms_version":locked.get::<String,_>("terms_version"),
                    "catalog_version":locked.get::<i64,_>("catalog_version"),
                    "not_a_tax_invoice":true,"entitlement_activated":false});
                sqlx::query("UPDATE commercial_cashfree_sandbox_orders SET status='VERIFIED',provider_payment_id=$2,verified_at=NOW() WHERE id=$1")
                    .bind(id).bind(&payment).execute(&mut *tx).await?;
                let fulfillment: Value = sqlx::query_scalar(
                    "SELECT jsonb_build_object('sku',sku,'starts_at',starts_at,'ends_at',ends_at,
                        'cycle_number',cycle_number,'promotion_days',promotion_days,'multi_role_accounts',multi_role_accounts)
                     FROM commercial_sandbox_entitlements WHERE order_id=$1",
                )
                .bind(id)
                .fetch_one(&mut *tx)
                .await?;
                receipt["test_fulfillment"] = fulfillment;
                sqlx::query("INSERT INTO commercial_cashfree_sandbox_receipts(order_id,receipt_number,receipt_snapshot)
                    VALUES($1,$2,$3)")
                    .bind(id).bind(format!("TEST-{}",id.simple())).bind(receipt).execute(&mut *tx).await?;
            } else if order["order_status"].as_str() == Some("EXPIRED") {
                // Retain the reservation for manual review until expiry/late-payment policy is verified.
                sqlx::query(
                    "UPDATE commercial_cashfree_sandbox_orders SET status='REVIEW' WHERE id=$1",
                )
                .bind(id)
                .execute(&mut *tx)
                .await?;
            }
        }
        tx.commit().await?;
    }
    let current = sqlx::query("SELECT o.status,r.receipt_number,r.receipt_snapshot,r.email_status FROM commercial_cashfree_sandbox_orders o
        LEFT JOIN commercial_cashfree_sandbox_receipts r ON r.order_id=o.id WHERE o.id=$1")
        .bind(id).fetch_one(&state.db).await?;
    Ok(
        json!({"id":id,"status":current.get::<String,_>("status"),"environment":"sandbox",
        "receipt_number":current.get::<Option<String>,_>("receipt_number"),
        "receipt":current.get::<Option<Value>,_>("receipt_snapshot"),"email_status":current.get::<Option<String>,_>("email_status"),"entitlement_activated":false}),
    )
}

pub async fn status(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    let keys = configured(&state)?;
    let allowed: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM commercial_cashfree_sandbox_orders o
        JOIN rmc_plants p ON p.id=o.plant_id WHERE o.id=$1 AND o.payer_id=$2 AND p.id=$3 AND p.is_active
        AND (($4 IN ('owner','plant_owner') AND p.owner_id=$2) OR EXISTS(SELECT 1 FROM plant_staff ps
            WHERE ps.plant_id=p.id AND ps.user_id=$2 AND ps.role=$4 AND ps.is_active AND ps.removed_at IS NULL AND ps.employment_status='ACTIVE')))")
        .bind(id).bind(user.user_id).bind(keys.2).bind(&user.role).fetch_one(&state.db).await?;
    if !role_allowed(&user.role) || !allowed {
        return Err(AppError::NotFound("Order not found".into()));
    }
    Ok((
        crate::auth::NO_STORE,
        Json(reconcile(&state, id, &keys).await?),
    ))
}

pub async fn webhook(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, AppError> {
    let keys = configured(&state)?;
    let timestamp = headers
        .get("x-webhook-timestamp")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let signature = headers
        .get("x-webhook-signature")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !cashfree_sandbox::verify_signature(&keys.1, timestamp, signature, &body) {
        return Err(AppError::Unauthorized("Invalid webhook signature".into()));
    }
    let event: Value = serde_json::from_slice(&body)
        .map_err(|_| AppError::BadRequest("Invalid webhook".into()))?;
    let gateway = event["data"]["order"]["order_id"]
        .as_str()
        .ok_or_else(|| AppError::BadRequest("Missing order ID".into()))?;
    let id: Option<Uuid> = sqlx::query_scalar("SELECT id FROM commercial_cashfree_sandbox_orders WHERE gateway_order_id=$1 AND plant_id=$2")
        .bind(gateway).bind(keys.2).fetch_optional(&state.db).await?;
    if let Some(id) = id {
        reconcile(&state, id, &keys).await?;
    }
    Ok(Json(json!({"accepted":true})))
}

/// Durable test email delivery, limited to a separately configured mailbox.
pub async fn tick_email(state: &AppState) -> Result<(), AppError> {
    let Ok(keys) = configured(state) else {
        return Ok(());
    };
    let Some(recipient) = std::env::var("COMMERCIAL_CASHFREE_TEST_EMAIL")
        .ok()
        .filter(|v| !v.is_empty() && v.contains('@') && !v.chars().any(char::is_whitespace))
    else {
        return Ok(());
    };
    let email = crate::services::email_service::EmailService::new(
        state.config.email_api_key.clone(),
        state.config.email_from_address.clone(),
    );
    if email.validate_config().is_err() {
        return Ok(());
    }
    // The provider's 24h idempotency retention must not be exceeded.
    sqlx::query(
        "UPDATE commercial_cashfree_sandbox_receipts r SET email_status='UNCERTAIN'
        FROM commercial_cashfree_sandbox_orders o WHERE o.id=r.order_id AND o.plant_id=$1
        AND r.email_status IN ('PENDING','SENDING') AND r.email_available_at<=NOW()
        AND (r.email_attempts>=6 OR r.first_email_attempt_at<=NOW()-INTERVAL '23 hours')",
    )
    .bind(keys.2)
    .execute(&state.db)
    .await?;
    let claimed = sqlx::query("WITH due AS (
        SELECT r.order_id FROM commercial_cashfree_sandbox_receipts r
        JOIN commercial_cashfree_sandbox_orders o ON o.id=r.order_id
        WHERE o.plant_id=$1 AND o.status='VERIFIED' AND lower(o.billing_email)=lower($2)
        AND r.email_status IN ('PENDING','SENDING') AND r.email_available_at<=NOW() AND r.email_attempts<6
        AND (r.first_email_attempt_at IS NULL OR r.first_email_attempt_at>NOW()-INTERVAL '23 hours')
        ORDER BY r.created_at LIMIT 1 FOR UPDATE OF r SKIP LOCKED
        ) UPDATE commercial_cashfree_sandbox_receipts r SET email_status='SENDING',
        email_attempts=r.email_attempts+1,email_available_at=NOW()+INTERVAL '2 minutes',
        first_email_attempt_at=COALESCE(r.first_email_attempt_at,NOW())
        FROM due WHERE r.order_id=due.order_id
        RETURNING r.order_id,r.receipt_number,r.receipt_snapshot,r.email_attempts")
        .bind(keys.2).bind(&recipient).fetch_optional(&state.db).await?;
    let Some(row) = claimed else {
        return Ok(());
    };
    let id: Uuid = row.get("order_id");
    let attempt: i32 = row.get("email_attempts");
    let receipt: Value = row.get("receipt_snapshot");
    let minor = receipt["total_minor"].as_i64().unwrap_or_default();
    let text = format!("SANDBOX TEST — no real payment, no tax invoice, no access activation.\nReceipt: {}\nPackage: {}\nTest amount: INR {}.{:02}\nProvider order: {}\nProvider payment: {}\nSupport: +91 74982 86760 / support@trackmyrmc.com",
        row.get::<String,_>("receipt_number"), receipt["sku"].as_str().unwrap_or("Unknown"),
        minor / 100, minor % 100, receipt["order_id"].as_str().unwrap_or(""),
        receipt["payment_id"].as_str().unwrap_or(""));
    let (status, provider) = match email
        .send_commercial_sandbox_receipt(&recipient, id, &text)
        .await
    {
        Ok(id) => ("ACCEPTED", Some(id)),
        Err("provider_rejected") => ("FAILED", None),
        Err(_) if attempt >= 6 => ("UNCERTAIN", None),
        Err(_) => ("PENDING", None),
    };
    sqlx::query("UPDATE commercial_cashfree_sandbox_receipts SET email_status=$3,email_provider_id=$4,
        email_available_at=NOW()+INTERVAL '2 minutes' WHERE order_id=$1 AND email_attempts=$2 AND email_status='SENDING'")
        .bind(id).bind(attempt).bind(status).bind(provider).execute(&state.db).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_amount_and_provider_identity() {
        let order = json!({"order_id":"test","order_currency":"INR","order_amount":79999.00});
        assert!(order_matches(&order, "test", 7999900));
        assert!(!order_matches(&order, "test", 7999901));
        assert!(!order_matches(&order, "other", 7999900));
        let payment = json!({"order_id":"test","payment_status":"SUCCESS","payment_currency":"INR","payment_amount":79999.00,"cf_payment_id":123});
        assert_eq!(
            successful_payment(&payment, "test", 7999900).as_deref(),
            Some("123")
        );
        assert!(successful_payment(&payment, "test", 7999901).is_none());
        assert!(successful_payment(&payment, "other", 7999900).is_none());
    }
}
