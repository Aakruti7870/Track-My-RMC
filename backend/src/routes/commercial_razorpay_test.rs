//! Standard Web Checkout acceptance harness. Test keys only; no commercial
//! fulfillment, invoices, live refunds or live access changes are possible here.
use super::plant_plans_routes::{read_catalog, CommercialCatalog};
use crate::{auth::AuthUser, error::AppError, state::AppState};
use axum::{
    extract::{rejection::JsonRejection, Path, State},
    response::IntoResponse,
    Json,
};
use hmac::{Hmac, Mac};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::Sha256;
use sqlx::Row;
use uuid::Uuid;

const API: &str = "https://api.razorpay.com/v1";
const TERMS: &str = "razorpay-test-v1";
const PACKAGES: &[(&str, &str)] = &[
    ("ESSENTIAL_1M", "Essential Monthly"),
    ("PROFESSIONAL_3M", "Professional Quarterly"),
    ("BUSINESS_6M", "Business Plus"),
    ("ENTERPRISE_12M", "Enterprise 360 Annual"),
    ("PROMOTION_7D", "Visibility Boost - 7 days"),
    ("PROMOTION_15D", "Growth Boost - 15 days"),
    ("PROMOTION_30D", "Maximum Reach - 30 days"),
];

struct Config {
    key_id: String,
    secret: String,
    plant: Uuid,
}

fn disabled() -> AppError {
    AppError::NotFound("Razorpay test checkout unavailable".into())
}

fn config(state: &AppState) -> Result<Config, AppError> {
    if !matches!(
        state.config.environment.to_ascii_lowercase().as_str(),
        "development" | "test" | "staging" | "local"
    ) || std::env::var("COMMERCIAL_RAZORPAY_TEST_ENABLED").as_deref() != Ok("true")
    {
        return Err(disabled());
    }
    let key_id = std::env::var("RAZORPAY_KEY_ID").map_err(|_| disabled())?;
    let secret = std::env::var("RAZORPAY_KEY_SECRET").map_err(|_| disabled())?;
    if !key_id.starts_with("rzp_test_") || secret.len() < 16 {
        return Err(disabled());
    }
    let plant = std::env::var("COMMERCIAL_RAZORPAY_TEST_PLANT_ID")
        .ok()
        .and_then(|v| v.parse().ok())
        .ok_or_else(disabled)?;
    Ok(Config {
        key_id,
        secret,
        plant,
    })
}

fn provider_id(value: &str, prefix: &str) -> bool {
    value.strip_prefix(prefix).is_some_and(|s| {
        !s.is_empty() && s.len() <= 80 && s.bytes().all(|b| b.is_ascii_alphanumeric())
    })
}

fn verify_signature(secret: &str, order: &str, payment: &str, signature: &str) -> bool {
    if signature.len() != 64 || !provider_id(order, "order_") || !provider_id(payment, "pay_") {
        return false;
    }
    let Ok(bytes) = hex::decode(signature) else {
        return false;
    };
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret.as_bytes()) else {
        return false;
    };
    mac.update(order.as_bytes());
    mac.update(b"|");
    mac.update(payment.as_bytes());
    mac.verify_slice(&bytes).is_ok()
}

async fn allowed(
    state: &AppState,
    user: &AuthUser,
    c: &Config,
    plant: Uuid,
) -> Result<(), AppError> {
    if plant != c.plant || !matches!(user.role.as_str(), "owner" | "plant_owner") {
        return Err(disabled());
    }
    let yes: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM rmc_plants p JOIN users u ON u.id=p.owner_id
         WHERE p.id=$1 AND u.id=$2 AND p.is_active AND u.is_active AND u.role=$3
         AND u.work_email_verified_at IS NOT NULL
         AND NOT EXISTS(SELECT 1 FROM play_review_fixtures f WHERE f.plant_id=p.id OR f.user_id=u.id))",
    )
    .bind(plant)
    .bind(user.user_id)
    .bind(&user.role)
    .fetch_one(&state.db)
    .await?;
    if !yes {
        return Err(disabled());
    }
    Ok(())
}

fn provider_error() -> AppError {
    AppError::InternalError(
        "Razorpay test provider request unavailable; resume the existing order".into(),
    )
}

async fn response_json(response: reqwest::Response) -> Result<Value, AppError> {
    if response.status() == reqwest::StatusCode::UNAUTHORIZED {
        return Err(AppError::Unauthorized(
            "Razorpay test API credentials rejected".into(),
        ));
    }
    if !response.status().is_success() {
        return Err(provider_error());
    }
    response.json().await.map_err(|_| provider_error())
}

async fn get(c: &Config, path: &str) -> Result<Value, AppError> {
    let response = super::cashfree_sandbox::http()?
        .get(format!("{API}/{path}"))
        .basic_auth(&c.key_id, Some(&c.secret))
        .send()
        .await
        .map_err(|_| provider_error())?;
    response_json(response).await
}

fn order_matches(v: &Value, receipt: &str, amount: i64) -> bool {
    v["entity"].as_str() == Some("order")
        && v["receipt"].as_str() == Some(receipt)
        && v["amount"].as_i64() == Some(amount)
        && v["currency"].as_str() == Some("INR")
        && v["id"].as_str().is_some_and(|s| provider_id(s, "order_"))
}

fn captured(v: &Value, order: &str, payment: &str, amount: i64) -> bool {
    v["entity"].as_str() == Some("payment")
        && v["id"].as_str() == Some(payment)
        && v["order_id"].as_str() == Some(order)
        && v["amount"].as_i64() == Some(amount)
        && v["currency"].as_str() == Some("INR")
        && v["status"].as_str() == Some("captured")
        && v["captured"].as_bool() == Some(true)
        && v["amount_refunded"].as_i64() == Some(0)
}

pub async fn context(
    State(state): State<AppState>,
    user: AuthUser,
    Path(plant): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    let c = config(&state)?;
    allowed(&state, &user, &c, plant).await?;
    let catalog = read_catalog(&state).await?;
    let packages: Vec<_> = PACKAGES
        .iter()
        .map(|(sku, name)| json!({"sku":sku,"name":name,"amount_minor":catalog.price(sku)}))
        .collect();
    let pending: Option<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',id,'sku',sku,'request_key',request_key,
         'catalog_version',catalog_version,'amount_minor',amount_minor,'status',status)
         FROM commercial_razorpay_test_orders WHERE plant_id=$1 AND payer_id=$2
         AND status IN ('CREATING','PENDING')",
    )
    .bind(plant)
    .bind(user.user_id)
    .fetch_optional(&state.db)
    .await?;
    let verified: Option<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',o.id,'amount_minor',o.amount_minor,
         'provider_payment_id',o.provider_payment_id,'refund_verified',r.order_id IS NOT NULL)
         FROM commercial_razorpay_test_orders o
         LEFT JOIN commercial_razorpay_test_refund_evidence r ON r.order_id=o.id
         WHERE o.plant_id=$1 AND o.payer_id=$2 AND o.status='VERIFIED'
         ORDER BY o.verified_at DESC LIMIT 1",
    )
    .bind(plant)
    .bind(user.user_id)
    .fetch_optional(&state.db)
    .await?;
    Ok((
        crate::auth::NO_STORE,
        Json(json!({"environment":"test","plant_id":plant,
        "catalog_version":catalog.version,"terms_version":TERMS,"packages":packages,
        "pending":pending,"verified":verified})),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateOrder {
    plant_id: Uuid,
    sku: String,
    request_key: Uuid,
    catalog_version: i64,
    terms_version: String,
    accepted: bool,
}

pub async fn create_order(
    State(state): State<AppState>,
    user: AuthUser,
    Json(input): Json<CreateOrder>,
) -> Result<impl IntoResponse, AppError> {
    let c = config(&state)?;
    allowed(&state, &user, &c, input.plant_id).await?;
    if !input.accepted || input.terms_version != TERMS {
        return Err(AppError::BadRequest(
            "Accept the test checkout terms".into(),
        ));
    }
    let mut tx = state.db.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(184,20261211)")
        .execute(&mut *tx)
        .await?;
    sqlx::query("SELECT id FROM rmc_plants WHERE id=$1 FOR UPDATE")
        .bind(input.plant_id)
        .execute(&mut *tx)
        .await?;
    let catalog: CommercialCatalog =
        sqlx::query_as("SELECT version,prices FROM commercial_catalog_versions WHERE version=$1")
            .bind(input.catalog_version)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| AppError::BadRequest("Unknown price version".into()))?;
    let amount = catalog
        .price(&input.sku)
        .filter(|a| (100..=100000000).contains(a))
        .ok_or_else(|| AppError::BadRequest("Invalid package or amount".into()))?;
    let existing = sqlx::query(
        "SELECT id,plant_id,sku,catalog_version,amount_minor,receipt,provider_order_id,status
        FROM commercial_razorpay_test_orders WHERE payer_id=$1 AND request_key=$2 FOR UPDATE",
    )
    .bind(user.user_id)
    .bind(input.request_key)
    .fetch_optional(&mut *tx)
    .await?;
    let (id, receipt, stored_order) = if let Some(row) = existing {
        if row.get::<Uuid, _>("plant_id") != input.plant_id
            || row.get::<String, _>("sku") != input.sku
            || row.get::<i64, _>("catalog_version") != catalog.version
            || row.get::<i64, _>("amount_minor") != amount
            || row.get::<String, _>("status") == "VERIFIED"
        {
            return Err(AppError::Conflict(
                "Existing test order identity or state differs".into(),
            ));
        }
        (
            row.get::<Uuid, _>("id"),
            row.get::<String, _>("receipt"),
            row.get::<Option<String>, _>("provider_order_id"),
        )
    } else {
        let latest: i64 =
            sqlx::query_scalar("SELECT MAX(version) FROM commercial_catalog_versions")
                .fetch_one(&mut *tx)
                .await?;
        if latest != catalog.version {
            return Err(AppError::Conflict("Refresh current package pricing".into()));
        }
        let id = Uuid::new_v4();
        let receipt = format!("rzpt_{}", id.simple());
        sqlx::query(
            "INSERT INTO commercial_razorpay_test_orders
            (id,plant_id,payer_id,request_key,catalog_version,sku,amount_minor,receipt)
            VALUES($1,$2,$3,$4,$5,$6,$7,$8)",
        )
        .bind(id)
        .bind(input.plant_id)
        .bind(user.user_id)
        .bind(input.request_key)
        .bind(catalog.version)
        .bind(&input.sku)
        .bind(amount)
        .bind(&receipt)
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            if e.as_database_error()
                .is_some_and(|d| d.is_unique_violation())
            {
                AppError::Conflict("Resume the existing test order".into())
            } else {
                e.into()
            }
        })?;
        (id, receipt, None)
    };
    tx.commit().await?;
    let order = if let Some(order) = stored_order {
        order
    } else {
        // Stable unique receipt survives timeout/retry. Serialize creation for
        // the same reserved local order and recover by receipt before POST.
        let mut tx = state.db.begin().await?;
        let known: Option<String> = sqlx::query_scalar(
            "SELECT provider_order_id FROM commercial_razorpay_test_orders WHERE id=$1 FOR UPDATE",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        if let Some(order) = known {
            tx.commit().await?;
            order
        } else {
            let response = super::cashfree_sandbox::http()?
                .get(format!("{API}/orders"))
                .query(&[("receipt", receipt.as_str())])
                .basic_auth(&c.key_id, Some(&c.secret))
                .send()
                .await
                .map_err(|_| provider_error())?;
            let list = response_json(response).await?;
            let items = list["items"].as_array().ok_or_else(provider_error)?;
            let matches: Vec<_> = items
                .iter()
                .filter(|v| v["receipt"].as_str() == Some(receipt.as_str()))
                .collect();
            let value = if matches.len() == 1 {
                matches[0].clone()
            } else if matches.is_empty() && items.is_empty() {
                let response = super::cashfree_sandbox::http()?
                    .post(format!("{API}/orders"))
                    .basic_auth(&c.key_id,Some(&c.secret))
                    .json(&json!({"amount":amount,"currency":"INR","receipt":receipt,"partial_payment":false}))
                    .send().await.map_err(|_| provider_error())?;
                response_json(response).await?
            } else {
                return Err(AppError::Conflict(
                    "Razorpay order recovery requires review".into(),
                ));
            };
            if !order_matches(&value, &receipt, amount) {
                return Err(AppError::Conflict(
                    "Provider order identity mismatch".into(),
                ));
            }
            let order = value["id"].as_str().ok_or_else(provider_error)?.to_owned();
            sqlx::query("UPDATE commercial_razorpay_test_orders SET provider_order_id=$2,status='PENDING' WHERE id=$1")
                .bind(id).bind(&order).execute(&mut *tx).await?;
            tx.commit().await?;
            order
        }
    };
    Ok((
        crate::auth::NO_STORE,
        Json(json!({"id":id,"order_id":order,"amount":amount,
        "currency":"INR","key_id":c.key_id,"environment":"test"})),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VerifyPayment {
    id: Uuid,
    razorpay_order_id: String,
    razorpay_payment_id: String,
    razorpay_signature: String,
}

pub async fn verify_payment(
    State(state): State<AppState>,
    user: AuthUser,
    input: Result<Json<VerifyPayment>, JsonRejection>,
) -> Result<impl IntoResponse, AppError> {
    let Json(input) = input.map_err(|_| {
        AppError::BadRequest("Missing or invalid payment verification fields".into())
    })?;
    let c = config(&state)?;
    let row = sqlx::query(
        "SELECT plant_id,provider_order_id,amount_minor,receipt
        FROM commercial_razorpay_test_orders WHERE id=$1 AND payer_id=$2",
    )
    .bind(input.id)
    .bind(user.user_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(disabled)?;
    allowed(&state, &user, &c, row.get("plant_id")).await?;
    let order: String = row
        .get::<Option<String>, _>("provider_order_id")
        .ok_or_else(disabled)?;
    if order != input.razorpay_order_id
        || !verify_signature(
            &c.secret,
            &order,
            &input.razorpay_payment_id,
            &input.razorpay_signature,
        )
    {
        return Err(AppError::BadRequest(
            "Invalid payment signature or order identity".into(),
        ));
    }
    let amount: i64 = row.get("amount_minor");
    let receipt: String = row.get("receipt");
    let provider_order = get(&c, &format!("orders/{order}")).await?;
    let payment = get(&c, &format!("payments/{}", input.razorpay_payment_id)).await?;
    if !order_matches(&provider_order, &receipt, amount)
        || provider_order["id"].as_str() != Some(order.as_str())
        || provider_order["status"].as_str() != Some("paid")
        || provider_order["amount_paid"].as_i64() != Some(amount)
        || !captured(&payment, &order, &input.razorpay_payment_id, amount)
    {
        return Err(AppError::Conflict(
            "Test payment not yet captured or payment identity differs".into(),
        ));
    }
    post_verified(&state, input.id, &input.razorpay_payment_id).await?;
    Ok((
        crate::auth::NO_STORE,
        Json(
            json!({"success":true,"status":"VERIFIED","environment":"test",
        "id":input.id,"entitlement_activated":false}),
        ),
    ))
}

async fn post_verified(state: &AppState, id: Uuid, payment: &str) -> Result<(), AppError> {
    let changed = sqlx::query(
        "UPDATE commercial_razorpay_test_orders SET status='VERIFIED',
        provider_payment_id=$2,verified_at=clock_timestamp() WHERE id=$1 AND status='PENDING'",
    )
    .bind(id)
    .bind(payment)
    .execute(&state.db)
    .await?;
    if changed.rows_affected() == 0 {
        let same: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM commercial_razorpay_test_orders
            WHERE id=$1 AND status='VERIFIED' AND provider_payment_id=$2)",
        )
        .bind(id)
        .bind(payment)
        .fetch_one(&state.db)
        .await?;
        if !same {
            return Err(AppError::Conflict("Test payment identity changed".into()));
        }
    }
    Ok(())
}

/// Browser-close recovery, using only independently fetched provider evidence.
/// This endpoint never claims that a callback signature was verified.
pub async fn reconcile(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    let c = config(&state)?;
    let row = sqlx::query(
        "SELECT plant_id,provider_order_id,amount_minor,receipt,status
        FROM commercial_razorpay_test_orders WHERE id=$1 AND payer_id=$2",
    )
    .bind(id)
    .bind(user.user_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(disabled)?;
    allowed(&state, &user, &c, row.get("plant_id")).await?;
    let mut status: String = row.get("status");
    if let Some(order) = row.get::<Option<String>, _>("provider_order_id") {
        let amount: i64 = row.get("amount_minor");
        let receipt: String = row.get("receipt");
        let provider_order = get(&c, &format!("orders/{order}")).await?;
        if !order_matches(&provider_order, &receipt, amount)
            || provider_order["id"].as_str() != Some(order.as_str())
        {
            return Err(AppError::Conflict(
                "Provider order identity mismatch".into(),
            ));
        }
        if provider_order["status"].as_str() == Some("paid")
            && provider_order["amount_paid"].as_i64() == Some(amount)
        {
            let payments = get(&c, &format!("orders/{order}/payments")).await?;
            let items = payments["items"].as_array().ok_or_else(provider_error)?;
            let matches: Vec<_> = items
                .iter()
                .filter_map(|v| {
                    let payment = v["id"].as_str()?;
                    (provider_id(payment, "pay_") && captured(v, &order, payment, amount))
                        .then_some(payment)
                })
                .collect();
            if matches.len() != 1 {
                return Err(AppError::Conflict(
                    "Test payment needs provider review".into(),
                ));
            }
            post_verified(&state, id, matches[0]).await?;
            status = "VERIFIED".to_owned();
        } else if status == "VERIFIED" {
            return Err(AppError::Conflict(
                "Previously verified test payment requires review".into(),
            ));
        }
    }
    Ok((
        crate::auth::NO_STORE,
        Json(json!({"id":id,"status":status,"environment":"test",
        "verification_source":"provider_api","entitlement_activated":false})),
    ))
}

/// Inspect a refund initiated separately in Razorpay Test Mode. This route
/// performs GET requests only and cannot submit or repeat a refund.
pub async fn verify_refund(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    let c = config(&state)?;
    let row = sqlx::query(
        "SELECT plant_id,provider_order_id,provider_payment_id,amount_minor,receipt
         FROM commercial_razorpay_test_orders
         WHERE id=$1 AND payer_id=$2 AND status='VERIFIED'",
    )
    .bind(id)
    .bind(user.user_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(disabled)?;
    allowed(&state, &user, &c, row.get("plant_id")).await?;
    let order: String = row.get("provider_order_id");
    let payment: String = row.get("provider_payment_id");
    let amount: i64 = row.get("amount_minor");
    let receipt: String = row.get("receipt");
    let provider_order = get(&c, &format!("orders/{order}")).await?;
    let p = get(&c, &format!("payments/{payment}")).await?;
    if !order_matches(&provider_order, &receipt, amount)
        || provider_order["id"].as_str() != Some(order.as_str())
        || provider_order["status"].as_str() != Some("paid")
        || provider_order["amount_paid"].as_i64() != Some(amount)
        || p["entity"].as_str() != Some("payment")
        || p["id"].as_str() != Some(payment.as_str())
        || p["order_id"].as_str() != Some(order.as_str())
        || p["currency"].as_str() != Some("INR")
        || p["amount"].as_i64() != Some(amount)
        || p["amount_refunded"].as_i64() != Some(amount)
        || p["status"].as_str() != Some("refunded")
    {
        return Err(AppError::Conflict(
            "Full test refund not yet confirmed".into(),
        ));
    }
    let list = get(&c, &format!("payments/{payment}/refunds?count=100")).await?;
    let ids = complete_test_refunds(&list, &payment, amount)?;
    sqlx::query(
        "INSERT INTO commercial_razorpay_test_refund_evidence
         (order_id,provider_payment_id,amount_minor,provider_refund_ids)
         VALUES($1,$2,$3,$4) ON CONFLICT(order_id) DO NOTHING",
    )
    .bind(id)
    .bind(&payment)
    .bind(amount)
    .bind(&ids)
    .execute(&state.db)
    .await?;
    let saved: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM commercial_razorpay_test_refund_evidence
         WHERE order_id=$1 AND provider_payment_id=$2 AND amount_minor=$3
           AND provider_refund_ids=$4)",
    )
    .bind(id)
    .bind(&payment)
    .bind(amount)
    .bind(&ids)
    .fetch_one(&state.db)
    .await?;
    if !saved {
        return Err(AppError::Conflict("Test refund identity changed".into()));
    }
    Ok((
        crate::auth::NO_STORE,
        Json(json!({"id":id,"environment":"test","refund_verified":true,
            "amount_minor":amount,"entitlement_activated":false})),
    ))
}

fn complete_test_refunds(
    list: &Value,
    payment: &str,
    amount: i64,
) -> Result<Vec<String>, AppError> {
    let entries = list["items"].as_array().ok_or_else(provider_error)?;
    if entries.is_empty()
        || entries.len() >= 100
        || list["entity"].as_str() != Some("collection")
        || list["count"].as_u64() != Some(entries.len() as u64)
    {
        return Err(AppError::Conflict(
            "Complete test refund list required".into(),
        ));
    }
    let mut ids = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut total = 0_i64;
    for r in entries {
        let id = r["id"].as_str().ok_or_else(provider_error)?;
        if !provider_id(id, "rfnd_")
            || !seen.insert(id)
            || r["entity"].as_str() != Some("refund")
            || r["payment_id"].as_str() != Some(payment)
            || r["currency"].as_str() != Some("INR")
        {
            return Err(AppError::Conflict("Test refund identity mismatch".into()));
        }
        match r["status"].as_str() {
            Some("processed") => {
                let minor = r["amount"]
                    .as_i64()
                    .filter(|v| *v > 0 && *v <= amount)
                    .ok_or_else(provider_error)?;
                total = total.checked_add(minor).ok_or_else(provider_error)?;
                ids.push(id.to_owned());
            }
            Some("failed") => {}
            _ => return Err(AppError::Conflict("Test refund remains unresolved".into())),
        }
    }
    if total != amount {
        return Err(AppError::Conflict(
            "Full test refund amount not confirmed".into(),
        ));
    }
    ids.sort();
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_tampered_or_malformed_signatures() {
        let secret = "synthetic-key-for-unit-test";
        let order = "order_Test123";
        let payment = "pay_Test456";
        let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(format!("{order}|{payment}").as_bytes());
        let signature = hex::encode(mac.finalize().into_bytes());
        assert!(verify_signature(secret, order, payment, &signature));
        assert!(!verify_signature(secret, order, "pay_Other", &signature));
        assert!(!verify_signature(
            secret,
            "order_Other",
            payment,
            &signature
        ));
        assert!(!verify_signature("wrong", order, payment, &signature));
        assert!(!verify_signature(secret, order, payment, "00"));
        assert!(!verify_signature(secret, order, "../pay_bad", &signature));
    }

    #[test]
    fn refund_evidence_requires_exact_full_processed_amount() {
        let mut list = json!({"entity":"collection","count":1,"items":[
            {"entity":"refund","id":"rfnd_Test1","payment_id":"pay_Test1",
             "currency":"INR","amount":100,"status":"processed"}]});
        assert_eq!(
            complete_test_refunds(&list, "pay_Test1", 100).unwrap(),
            vec!["rfnd_Test1".to_owned()]
        );
        assert!(complete_test_refunds(&list, "pay_Other", 100).is_err());
        assert!(complete_test_refunds(&list, "pay_Test1", 101).is_err());
        list["items"][0]["status"] = json!("pending");
        assert!(complete_test_refunds(&list, "pay_Test1", 100).is_err());
    }

    #[test]
    fn payment_must_be_captured_and_match_exact_minor_units() {
        let mut p = json!({"entity":"payment","id":"pay_Test456","order_id":"order_Test123",
            "amount":999900,"currency":"INR","status":"captured","captured":true,"amount_refunded":0});
        assert!(captured(&p, "order_Test123", "pay_Test456", 999900));
        assert!(!captured(&p, "order_Test123", "pay_Test456", 999901));
        p["status"] = json!("authorized");
        assert!(!captured(&p, "order_Test123", "pay_Test456", 999900));
        p["status"] = json!("captured");
        p["amount_refunded"] = json!(100);
        assert!(!captured(&p, "order_Test123", "pay_Test456", 999900));
    }
}
