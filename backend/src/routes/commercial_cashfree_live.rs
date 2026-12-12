//! Live merchant commercial checkout. Never uses sandbox credentials or
//! physical-order payment routes. Collection is off until explicitly approved.
pub mod operations;
mod razorpay;
pub mod refunds;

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

const API: &str = "https://api.cashfree.com/pg";
const VERSION: &str = "2025-01-01";
const ORIGIN: &str = "https://trackmyrmc.com";

fn flag(name: &str) -> bool {
    std::env::var(name).ok().as_deref() == Some("true")
}

fn blocked() -> AppError {
    AppError::Conflict("Live commercial checkout is unavailable".into())
}

fn live_keys(state: &AppState) -> Result<(String, String), AppError> {
    if !state.config.environment.eq_ignore_ascii_case("production")
        || !flag("COMMERCIAL_LIVE_RECONCILE_ENABLED")
    {
        return Err(blocked());
    }
    let id = std::env::var("COMMERCIAL_LIVE_CLIENT_ID").unwrap_or_default();
    let secret = std::env::var("COMMERCIAL_LIVE_CLIENT_SECRET").unwrap_or_default();
    if !id.trim().is_empty() && secret.len() >= 16 {
        return Ok((id, secret));
    }
    // Empty pair is an internal sentinel for Razorpay-only reconciliation.
    // Every Cashfree network call checks the credential pair.
    razorpay::keys()?;
    Ok((String::new(), String::new()))
}

fn require_cashfree(keys: &(String, String)) -> Result<(), AppError> {
    if keys.0.trim().is_empty() || keys.1.len() < 16 {
        return Err(blocked());
    }
    Ok(())
}

fn selected_provider() -> Result<&'static str, AppError> {
    match std::env::var("COMMERCIAL_PAYMENT_PROVIDER").as_deref() {
        Ok("razorpay") => Ok("razorpay"),
        Ok("cashfree") | Err(_) => Ok("cashfree"),
        _ => Err(blocked()),
    }
}

fn checkout_response(
    id: Uuid,
    gateway: &str,
    session: &str,
    minor: i64,
) -> Result<Value, AppError> {
    if razorpay::is_order(gateway) {
        Ok(
            json!({"id":id,"environment":"production","provider":"razorpay",
            "amount_minor":minor,"currency":"INR","order_id":session,
            "key_id":razorpay::checkout_key()?}),
        )
    } else {
        Ok(
            json!({"id":id,"environment":"production","provider":"cashfree",
            "amount_minor":minor,"payment_session_id":session}),
        )
    }
}

struct Merchant {
    seller: String,
    address: String,
    terms_version: String,
    terms_url: String,
    refund_url: String,
}

fn required(name: &str, min: usize, max: usize) -> Result<String, AppError> {
    let value = std::env::var(name).unwrap_or_default();
    if !(min..=max).contains(&value.trim().chars().count()) || value.chars().any(char::is_control) {
        return Err(blocked());
    }
    Ok(value.trim().to_owned())
}

fn policy_url(name: &str) -> Result<String, AppError> {
    let url = required(name, 25, 500)?;
    if !url.starts_with("https://trackmyrmc.com/")
        || url.chars().any(char::is_whitespace)
        || url.contains('\\')
    {
        return Err(blocked());
    }
    Ok(url)
}

fn merchant(state: &AppState) -> Result<Merchant, AppError> {
    let keys = live_keys(state)?;
    if selected_provider()? == "razorpay" {
        razorpay::checkout_key()?;
    } else {
        require_cashfree(&keys)?;
    }
    // Deliberately support ordinary invoices only for an accountant-approved
    // unregistered seller. Registered GST suppliers require the separate
    // GST/IRN/credit-note implementation, not a zero-tax fallback.
    if !flag("COMMERCIAL_LIVE_CHECKOUT_ENABLED")
        || !flag("COMMERCIAL_LIVE_REQUIRE_ANNUAL")
        || !flag("COMMERCIAL_LIVE_MERCHANT_APPROVED")
        || !flag("COMMERCIAL_LIVE_EMAIL_ENABLED")
        || std::env::var("COMMERCIAL_LIVE_TAX_MODE").ok().as_deref()
            != Some("UNREGISTERED_APPROVED")
    {
        return Err(blocked());
    }
    crate::services::email_service::EmailService::new(
        state.config.email_api_key.clone(),
        state.config.email_from_address.clone(),
    )
    .validate_config()
    .map_err(|_| blocked())?;
    Ok(Merchant {
        seller: required("COMMERCIAL_LIVE_SELLER_NAME", 2, 200)?,
        address: required("COMMERCIAL_LIVE_SELLER_ADDRESS", 5, 500)?,
        terms_version: required("COMMERCIAL_LIVE_TERMS_VERSION", 3, 100)?,
        terms_url: policy_url("COMMERCIAL_LIVE_TERMS_URL")?,
        refund_url: policy_url("COMMERCIAL_LIVE_REFUND_URL")?,
    })
}

fn role_allowed(role: &str) -> bool {
    matches!(role, "owner" | "plant_owner" | "admin")
        || super::staff_lifecycle::ROLES.contains(&role)
}

// Commercial purchases create a financial obligation. Operational staff may
// read lifecycle status and reconcile their own historical payments, but
// only the registered owner can initiate or resume a live checkout.
fn purchase_role_allowed(role: &str) -> bool {
    matches!(role, "owner" | "plant_owner")
}

fn web_origin(headers: &HeaderMap) -> Result<(), AppError> {
    if headers.get("origin").and_then(|h| h.to_str().ok()) != Some(ORIGIN) {
        return Err(AppError::Forbidden(
            "Independent web checkout required".into(),
        ));
    }
    Ok(())
}

async fn member(state: &AppState, user: &AuthUser, plant: Uuid) -> Result<bool, AppError> {
    if !role_allowed(&user.role) {
        return Ok(false);
    }
    Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM rmc_plants p JOIN users u ON u.id=$2
        WHERE p.id=$1 AND p.is_active AND u.is_active AND u.role=$3
        AND u.work_email_verified_at IS NOT NULL
        AND EXISTS(SELECT 1 FROM plant_listing_requests r WHERE r.plant_id=p.id AND r.status='APPROVED')
        AND NOT EXISTS(SELECT 1 FROM play_review_fixtures f WHERE f.plant_id=p.id OR f.user_id=u.id)
        AND (($3 IN ('owner','plant_owner') AND p.owner_id=u.id) OR EXISTS(
        SELECT 1 FROM plant_staff ps WHERE ps.plant_id=p.id AND ps.user_id=u.id AND ps.role=$3
        AND ps.is_active AND ps.removed_at IS NULL AND ps.employment_status='ACTIVE')))")
        .bind(plant).bind(user.user_id).bind(&user.role).fetch_one(&state.db).await?)
}

pub async fn context(
    State(state): State<AppState>,
    user: AuthUser,
    Path(plant): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    let seller = merchant(&state)?;
    if !member(&state, &user, plant).await? {
        return Err(AppError::NotFound("Commercial plant unavailable".into()));
    }
    let can_purchase = purchase_role_allowed(&user.role)
        && sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM rmc_plants WHERE id=$1 AND owner_id=$2 AND is_active)",
        )
        .bind(plant)
        .bind(user.user_id)
        .fetch_one(&state.db)
        .await?;
    let catalog = read_catalog(&state).await?;
    let packages: Vec<Value> = [
        ("ESSENTIAL_1M", "Essential Monthly"),
        ("PROFESSIONAL_3M", "Professional Quarterly"),
        ("BUSINESS_6M", "Business Plus"),
        ("ENTERPRISE_12M", "Enterprise 360 Annual"),
        ("PROMOTION_7D", "Visibility Boost - 7 days"),
        ("PROMOTION_15D", "Growth Boost - 15 days"),
        ("PROMOTION_30D", "Maximum Reach - 30 days"),
    ]
    .into_iter()
    .map(|(sku, name)| json!({"sku":sku,"name":name,"amount_minor":catalog.price(sku)}))
    .collect();
    let pending: Option<Value> = sqlx::query_scalar("SELECT jsonb_build_object('id',id,'sku',sku,
        'request_key',request_key,'status',status,'amount_minor',amount_minor,'catalog_version',catalog_version,
        'terms_version',terms_version,'terms_url',terms_url,'refund_url',refund_url,
        'provider',CASE WHEN gateway_order_id ~ '^rz[lr]_[0-9a-f]{32}$' THEN 'razorpay' ELSE 'cashfree' END)
        FROM commercial_live_orders WHERE plant_id=$1 AND payer_id=$2 AND status IN ('PENDING','REVIEW')")
        .bind(plant).bind(user.user_id).fetch_optional(&state.db).await?;
    let other_pending: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM commercial_live_orders
        WHERE plant_id=$1 AND payer_id<>$2 AND status IN ('PENDING','REVIEW'))",
    )
    .bind(plant)
    .bind(user.user_id)
    .fetch_one(&state.db)
    .await?;
    let recent: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',o.id,'sku',o.sku,'amount_minor',o.amount_minor,
        'invoice_number',i.invoice_number,'email_status',m.state,'refund_review',e.refund_review)
        FROM commercial_live_orders o JOIN commercial_live_invoices i ON i.order_id=o.id
        JOIN commercial_live_entitlements e ON e.order_id=o.id
        LEFT JOIN commercial_live_outbox m ON m.event_key='invoice/'||o.id::text
        WHERE o.plant_id=$1 AND o.payer_id=$2 ORDER BY o.verified_at DESC LIMIT 20",
    )
    .bind(plant)
    .bind(user.user_id)
    .fetch_all(&state.db)
    .await?;
    let cycle: Value = sqlx::query_scalar("WITH latest AS (SELECT cycle_number,count(*) AS n,
        jsonb_agg(duration_days ORDER BY duration_days) AS used FROM plant_promotion_cycle_purchases
        WHERE plant_id=$1 GROUP BY cycle_number ORDER BY cycle_number DESC LIMIT 1)
        SELECT jsonb_build_object('used_days',COALESCE((SELECT CASE WHEN n=3 THEN '[]'::jsonb ELSE used END FROM latest),'[]'::jsonb),
        'cycle_number',COALESCE((SELECT cycle_number+CASE WHEN n=3 THEN 1 ELSE 0 END FROM latest),1))")
        .bind(plant).fetch_one(&state.db).await?;
    Ok((
        crate::auth::NO_STORE,
        Json(json!({"environment":"production","plant_id":plant,
        "seller":seller.seller,"seller_address":seller.address,"terms_version":seller.terms_version,
        "terms_url":seller.terms_url,"refund_url":seller.refund_url,"catalog_version":catalog.version,
        "packages":packages,"pending":pending,"other_pending":other_pending,"recent":recent,"promotion_cycle":cycle,
        "can_purchase":can_purchase,
        "provider":selected_provider()?,
        "tax_minor":0,"tax_mode":"UNREGISTERED_APPROVED"})),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Checkout {
    plant_id: Uuid,
    sku: String,
    idempotency_key: String,
    catalog_version: i64,
    terms_version: String,
    accepted: bool,
}

fn amount_matches(value: &Value, minor: i64) -> bool {
    value.is_number()
        && value
            .to_string()
            .parse::<BigDecimal>()
            .ok()
            .is_some_and(|n| n * BigDecimal::from(100) == minor)
}

fn payment_ref(value: &Value) -> Option<String> {
    let id = value
        .as_str()
        .map(str::to_owned)
        .or_else(|| value.as_u64().map(|n| n.to_string()))?;
    ((!id.is_empty() && id.len() <= 100 && id.bytes().all(|b| b.is_ascii_digit()))
        || ["pay_", "rfnd_", "disp_"]
            .iter()
            .any(|prefix| razorpay::provider_id(&id, prefix)))
    .then_some(id)
}

fn order_matches(value: &Value, gateway: &str, minor: i64) -> bool {
    value["order_id"].as_str() == Some(gateway)
        && value["order_currency"].as_str() == Some("INR")
        && amount_matches(&value["order_amount"], minor)
}

async fn get(keys: &(String, String), gateway: &str, suffix: &str) -> Result<Value, AppError> {
    if razorpay::is_order(gateway) {
        return razorpay::get(gateway, suffix).await;
    }
    require_cashfree(keys)?;
    let response = cashfree_sandbox::http()?
        .get(format!("{API}/orders/{gateway}{suffix}"))
        .header("x-client-id", &keys.0)
        .header("x-client-secret", &keys.1)
        .header("x-api-version", VERSION)
        .send()
        .await
        .map_err(|_| AppError::Conflict("Payment provider unavailable; reconcile again".into()))?;
    if !response.status().is_success() {
        return Err(AppError::Conflict(
            "Payment provider verification unavailable".into(),
        ));
    }
    response
        .json()
        .await
        .map_err(|_| AppError::Conflict("Invalid provider response".into()))
}

pub async fn checkout(
    State(state): State<AppState>,
    user: AuthUser,
    headers: HeaderMap,
    Json(input): Json<Checkout>,
) -> Result<impl IntoResponse, AppError> {
    let seller = merchant(&state)?;
    let keys = live_keys(&state)?;
    web_origin(&headers)?;
    if !purchase_role_allowed(&user.role) || !input.accepted {
        return Err(AppError::Forbidden(
            "Registered plant owner and consent required".into(),
        ));
    }
    cashfree_sandbox::ensure_key(&input.idempotency_key)?;
    let mut tx = state.db.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(184,20261211)")
        .execute(&mut *tx)
        .await?;
    let identity = sqlx::query("SELECT p.name,concat_ws(', ',p.address_line,p.city,p.state,p.pincode) AS address_line,u.email,u.phone FROM rmc_plants p JOIN users u ON u.id=$2
        WHERE p.id=$1 AND p.is_active AND u.is_active AND u.role=$3 AND u.work_email_verified_at IS NOT NULL
        AND EXISTS(SELECT 1 FROM plant_listing_requests r WHERE r.plant_id=p.id AND r.status='APPROVED')
        AND NOT EXISTS(SELECT 1 FROM play_review_fixtures f WHERE f.plant_id=p.id OR f.user_id=u.id)
        AND $3 IN ('owner','plant_owner') AND p.owner_id=u.id FOR UPDATE OF p")
        .bind(input.plant_id).bind(user.user_id).bind(&user.role).fetch_optional(&mut *tx).await?
        .ok_or_else(|| AppError::Forbidden("Approved plant payer required".into()))?;
    let unlinked: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM commercial_registration_orders o JOIN users u ON u.id=$1
         WHERE o.billing_email=lower(u.email) AND o.billing_phone=ltrim(u.phone,'+') AND o.status<>'LINKED')",
    )
    .bind(user.user_id)
    .fetch_one(&mut *tx)
    .await?;
    if unlinked {
        return Err(AppError::Conflict(
            "A registration payment must be resolved before purchasing another package".into(),
        ));
    }
    let existing = sqlx::query(
        "SELECT id,plant_id,sku,catalog_version,terms_version,status FROM commercial_live_orders
        WHERE payer_id=$1 AND request_key=$2 FOR UPDATE",
    )
    .bind(user.user_id)
    .bind(&input.idempotency_key)
    .fetch_optional(&mut *tx)
    .await?;
    let id = if let Some(row) = existing {
        if row.get::<Uuid, _>("plant_id") != input.plant_id
            || row.get::<String, _>("sku") != input.sku
            || row.get::<i64, _>("catalog_version") != input.catalog_version
            || row.get::<String, _>("terms_version") != input.terms_version
            || row.get::<String, _>("status") != "PENDING"
        {
            return Err(AppError::Conflict(
                "Existing order identity changed or requires reconciliation".into(),
            ));
        }
        row.get::<Uuid, _>("id")
    } else {
        let catalog: CommercialCatalog = sqlx::query_as(
            "SELECT version,prices FROM commercial_catalog_versions ORDER BY version DESC LIMIT 1",
        )
        .fetch_one(&mut *tx)
        .await?;
        if catalog.version != input.catalog_version || input.terms_version != seller.terms_version {
            return Err(AppError::Conflict(
                "Pricing or terms changed; refresh checkout".into(),
            ));
        }
        let minor = catalog
            .price(&input.sku)
            .ok_or_else(|| AppError::BadRequest("Unknown package".into()))?;
        let email = identity
            .get::<Option<String>, _>("email")
            .filter(|v| v.contains('@') && !v.chars().any(char::is_whitespace))
            .ok_or_else(|| AppError::Conflict("Verified billing email required".into()))?;
        let phone = identity
            .get::<Option<String>, _>("phone")
            .unwrap_or_default();
        let phone = phone.trim_start_matches('+');
        if phone.len() != 12
            || !phone.starts_with("91")
            || !phone.bytes().all(|b| b.is_ascii_digit())
        {
            return Err(AppError::Conflict(
                "Valid Indian billing phone required".into(),
            ));
        }
        let address = identity
            .get::<Option<String>, _>("address_line")
            .filter(|v| v.trim().chars().count() >= 5)
            .ok_or_else(|| AppError::Conflict("Plant billing address required".into()))?;
        let id = Uuid::new_v4();
        sqlx::query("INSERT INTO commercial_live_orders(id,plant_id,payer_id,request_key,gateway_order_id,catalog_version,
            sku,amount_minor,seller_name,seller_address,tax_mode,billing_name,billing_address,billing_email,billing_phone,
            terms_version,terms_url,refund_url) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,'UNREGISTERED_APPROVED',$11,$12,$13,$14,$15,$16,$17)")
            .bind(id).bind(input.plant_id).bind(user.user_id).bind(&input.idempotency_key)
            .bind(if selected_provider()? == "razorpay" { format!("rzl_{}",id.simple()) } else { format!("trmc_live_{}",id.simple()) }).bind(catalog.version).bind(&input.sku).bind(minor)
            .bind(&seller.seller).bind(&seller.address).bind(identity.get::<String,_>("name")).bind(address).bind(email)
            .bind(phone).bind(&seller.terms_version).bind(&seller.terms_url).bind(&seller.refund_url)
            .execute(&mut *tx).await.map_err(|e| if e.as_database_error().is_some_and(|d| d.is_unique_violation() || d.code().as_deref()==Some("23514")) {
                AppError::Conflict("An unresolved order or unavailable promotion prevents checkout".into())
            } else {e.into()})?;
        id
    };
    tx.commit().await?;
    let mut tx = state.db.begin().await?;
    let row = sqlx::query("SELECT * FROM commercial_live_orders WHERE id=$1 FOR UPDATE")
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    if row.get::<String, _>("status") != "PENDING" {
        return Err(AppError::Conflict("Order requires reconciliation".into()));
    }
    let gateway: String = row.get("gateway_order_id");
    let minor: i64 = row.get("amount_minor");
    let session = if let Some(session) = row.get::<Option<String>, _>("session_id") {
        if razorpay::is_order(&gateway) {
            razorpay::checkout_key()?;
        } else {
            require_cashfree(&keys)?;
        }
        session
    } else if razorpay::is_order(&gateway) {
        let session = razorpay::create_session(&gateway, minor).await?;
        sqlx::query("UPDATE commercial_live_orders SET session_id=$2 WHERE id=$1")
            .bind(id)
            .bind(&session)
            .execute(&mut *tx)
            .await?;
        session
    } else {
        require_cashfree(&keys)?;
        let response=cashfree_sandbox::http()?.post(format!("{API}/orders"))
            .header("x-client-id",&keys.0).header("x-client-secret",&keys.1).header("x-api-version",VERSION)
            .header("x-idempotency-key",id.to_string()).json(&json!({"order_id":gateway,"order_amount":minor as f64/100.0,
            "order_currency":"INR","customer_details":{"customer_id":user.user_id.to_string(),"customer_phone":row.get::<String,_>("billing_phone"),
                "customer_email":row.get::<String,_>("billing_email")}}))
            .send().await.map_err(|_|AppError::Conflict("Provider response uncertain; resume same order".into()))?;
        if !response.status().is_success() {
            return Err(AppError::Conflict(
                "Provider order unavailable; reconcile before retrying".into(),
            ));
        }
        let value: Value = response
            .json()
            .await
            .map_err(|_| AppError::Conflict("Invalid provider order response".into()))?;
        if !order_matches(&value, &gateway, minor) {
            return Err(AppError::Conflict("Provider order mismatch".into()));
        }
        let session = value["payment_session_id"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 2048)
            .ok_or_else(|| AppError::Conflict("Missing hosted checkout session".into()))?
            .to_owned();
        sqlx::query("UPDATE commercial_live_orders SET session_id=$2 WHERE id=$1")
            .bind(id)
            .bind(&session)
            .execute(&mut *tx)
            .await?;
        session
    };
    tx.commit().await?;
    Ok((
        crate::auth::NO_STORE,
        Json(checkout_response(id, &gateway, &session, minor)?),
    ))
}

fn refund_minor(value: &Value) -> Option<i64> {
    use bigdecimal::ToPrimitive;
    let exact = value.to_string().parse::<BigDecimal>().ok()? * BigDecimal::from(100);
    let minor = exact.to_i64()?;
    (minor > 0 && exact == minor).then_some(minor)
}

// Provider lists are fetched independently of signed webhook content.
// Retain only identity, amount, status and deadline; never customer or card data.
struct ProviderException {
    kind: &'static str,
    id: String,
    amount: i64,
    status: String,
    respond_by: Option<String>,
    requires_review: bool,
}

fn provider_exceptions(
    refunds: &Value,
    disputes: &Value,
    gateway: &str,
    payment: &str,
    minor: i64,
) -> Result<Vec<ProviderException>, AppError> {
    let mut entries = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (kind, list) in [("REFUND", refunds), ("DISPUTE", disputes)] {
        let list = list
            .as_array()
            .ok_or_else(|| AppError::Conflict("Provider exception list unavailable".into()))?;
        for entry in list {
            let (id, amount, status, order_id, payment_id, currency, deadline) = if kind == "REFUND"
            {
                (
                    &entry["cf_refund_id"],
                    &entry["refund_amount"],
                    &entry["refund_status"],
                    &entry["order_id"],
                    &entry["cf_payment_id"],
                    &entry["refund_currency"],
                    None,
                )
            } else {
                (
                    &entry["cf_dispute_id"],
                    &entry["dispute_amount"],
                    &entry["dispute_status"],
                    &entry["order_details"]["order_id"],
                    &entry["order_details"]["cf_payment_id"],
                    &entry["dispute_amount_currency"],
                    entry["respond_by"].as_str(),
                )
            };
            let id = payment_ref(id)
                .ok_or_else(|| AppError::Conflict("Provider exception ID unavailable".into()))?;
            let amount = refund_minor(amount)
                .filter(|value| *value <= minor)
                .ok_or_else(|| AppError::Conflict("Provider exception amount mismatch".into()))?;
            let status = status
                .as_str()
                .filter(|v| {
                    !v.is_empty()
                        && v.len() <= 100
                        && v.bytes().all(|b| b.is_ascii_uppercase() || b == b'_')
                })
                .ok_or_else(|| {
                    AppError::Conflict("Provider exception status unavailable".into())
                })?;
            if order_id.as_str() != Some(gateway)
                || payment_ref(payment_id).as_deref() != Some(payment)
                || currency.as_str() != Some("INR")
                || !seen.insert((kind, id.clone()))
            {
                return Err(AppError::Conflict(
                    "Provider exception identity mismatch".into(),
                ));
            }
            let requires_review = if kind == "REFUND" {
                !matches!(status, "CANCELLED" | "FAILED" | "REJECTED")
            } else {
                !matches!(
                    status,
                    "DISPUTE_MERCHANT_WON"
                        | "CHARGEBACK_MERCHANT_WON"
                        | "RETRIEVAL_MERCHANT_WON"
                        | "PRE_ARBITRATION_MERCHANT_WON"
                        | "ARBITRATION_MERCHANT_WON"
                )
            };
            entries.push(ProviderException {
                kind,
                id,
                amount,
                status: status.to_owned(),
                respond_by: deadline
                    .filter(|v| v.len() <= 100 && !v.chars().any(char::is_control))
                    .map(str::to_owned),
                requires_review,
            });
        }
    }
    let mut total = 0_i64;
    for entry in entries
        .iter()
        .filter(|e| e.kind == "REFUND" && e.status == "SUCCESS")
    {
        total = total
            .checked_add(entry.amount)
            .ok_or_else(|| AppError::Conflict("Provider refund overflow".into()))?;
    }
    if total > minor {
        return Err(AppError::Conflict("Provider refunds exceed payment".into()));
    }
    Ok(entries)
}

async fn store_provider_exceptions(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    gateway: &str,
    payment: &str,
    entries: &[ProviderException],
) -> Result<bool, AppError> {
    for entry in entries {
        let result = sqlx::query(
            "INSERT INTO commercial_provider_exceptions(gateway_order_id,kind,provider_id,payment_id,
             amount_minor,provider_status,respond_by,requires_review)
             VALUES($1,$2,$3,$4,$5,$6,$7,$8)
             ON CONFLICT(kind,provider_id) DO UPDATE SET
                provider_status=CASE WHEN commercial_provider_exceptions.kind='REFUND'
                    AND commercial_provider_exceptions.provider_status='SUCCESS'
                    THEN 'SUCCESS' ELSE EXCLUDED.provider_status END,
                respond_by=EXCLUDED.respond_by,
                requires_review=CASE WHEN commercial_provider_exceptions.kind='REFUND'
                    AND commercial_provider_exceptions.provider_status='SUCCESS'
                    THEN TRUE ELSE EXCLUDED.requires_review END,
                last_checked_at=clock_timestamp()
             WHERE commercial_provider_exceptions.gateway_order_id=EXCLUDED.gateway_order_id
             AND commercial_provider_exceptions.payment_id=EXCLUDED.payment_id
             AND commercial_provider_exceptions.amount_minor=EXCLUDED.amount_minor",
        )
        .bind(gateway)
        .bind(entry.kind)
        .bind(&entry.id)
        .bind(payment)
        .bind(entry.amount)
        .bind(&entry.status)
        .bind(&entry.respond_by)
        .bind(entry.requires_review)
        .execute(&mut **tx)
        .await?;
        if result.rows_affected() != 1 {
            return Err(AppError::Conflict(
                "Provider exception already bound to another payment".into(),
            ));
        }
    }
    // Previously recorded unresolved events are retained even if omitted from
    // a later provider response.
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM commercial_provider_exceptions
         WHERE gateway_order_id=$1 AND (requires_review OR payment_id<>$2))",
    )
    .bind(gateway)
    .bind(payment)
    .fetch_one(&mut **tx)
    .await?)
}

async fn reconcile(state: &AppState, id: Uuid, keys: &(String, String)) -> Result<(), AppError> {
    let row=sqlx::query("SELECT plant_id,gateway_order_id,amount_minor,provider_payment_id,session_id FROM commercial_live_orders WHERE id=$1")
        .bind(id).fetch_one(&state.db).await?;
    let plant: Uuid = row.get("plant_id");
    let gateway: String = row.get("gateway_order_id");
    let minor: i64 = row.get("amount_minor");
    let mut payment: Option<String> = row.get("provider_payment_id");
    if razorpay::is_order(&gateway) {
        let session = if let Some(session) = row.get::<Option<String>, _>("session_id") {
            session
        } else {
            let Some(recovered) = razorpay::recover_session(&gateway, minor).await? else {
                return Ok(());
            };
            sqlx::query(
                "UPDATE commercial_live_orders SET session_id=$2 WHERE id=$1 AND session_id IS NULL",
            )
            .bind(id)
            .bind(&recovered)
            .execute(&state.db)
            .await?;
            let saved: Option<String> =
                sqlx::query_scalar("SELECT session_id FROM commercial_live_orders WHERE id=$1")
                    .bind(id)
                    .fetch_one(&state.db)
                    .await?;
            if saved.as_deref() != Some(recovered.as_str()) {
                return Err(AppError::Conflict("Provider order identity changed".into()));
            }
            recovered
        };
        razorpay::assert_session(&gateway, &session).await?;
        if let Some(prior) = payment.as_deref() {
            let evidence = get(keys, &gateway, "/payments").await?;
            let rows = evidence
                .as_array()
                .ok_or_else(|| AppError::Conflict("Payment evidence unavailable".into()))?;
            if rows.len() != 1
                || payment_ref(&rows[0]["cf_payment_id"]).as_deref() != Some(prior)
                || rows[0]["order_id"].as_str() != Some(gateway.as_str())
                || rows[0]["payment_currency"].as_str() != Some("INR")
                || !amount_matches(&rows[0]["payment_amount"], minor)
            {
                return Err(AppError::Conflict(
                    "Verified Razorpay payment identity changed".into(),
                ));
            }
        }
    }
    if payment.is_none() {
        let order = get(keys, &gateway, "").await?;
        if !order_matches(&order, &gateway, minor) {
            return Err(AppError::Conflict("Provider order mismatch".into()));
        }
        if order["order_status"].as_str() != Some("PAID") {
            if order["order_status"].as_str() == Some("EXPIRED") {
                sqlx::query("UPDATE commercial_live_orders SET status='REVIEW' WHERE id=$1 AND status='PENDING'")
                    .bind(id).execute(&state.db).await?;
            }
            return Ok(());
        }
        let payments = get(keys, &gateway, "/payments").await?;
        let mut matches: Vec<_> = payments
            .as_array()
            .ok_or_else(|| AppError::Conflict("Payment list unavailable".into()))?
            .iter()
            .filter(|p| {
                p["order_id"].as_str() == Some(gateway.as_str())
                    && p["payment_status"].as_str() == Some("SUCCESS")
                    && p["payment_currency"].as_str() == Some("INR")
                    && amount_matches(&p["payment_amount"], minor)
            })
            .filter_map(|p| payment_ref(&p["cf_payment_id"]))
            .collect();
        matches.sort();
        matches.dedup();
        if matches.len() != 1 {
            return Err(AppError::Conflict(
                "Provider payment identity requires review".into(),
            ));
        }
        payment = matches.pop();
    }
    let payment = payment.ok_or_else(|| AppError::Conflict("Payment ID unavailable".into()))?;
    // Independently reconcile refunds, never trust a webhook's amount or status.
    let refunds = get(keys, &gateway, "/refunds").await?;
    let list = refunds
        .as_array()
        .ok_or_else(|| AppError::Conflict("Refund list unavailable".into()))?;
    let mut entries = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut successful = 0_i64;
    for refund in list {
        let reference = refund["cf_refund_id"]
            .as_str()
            .map(str::to_owned)
            .or_else(|| refund["cf_refund_id"].as_u64().map(|n| n.to_string()))
            .filter(|s| {
                !s.is_empty()
                    && s.len() <= 100
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            })
            .ok_or_else(|| AppError::Conflict("Refund ID unavailable".into()))?;
        let amount = refund_minor(&refund["refund_amount"])
            .filter(|v| *v <= minor)
            .ok_or_else(|| AppError::Conflict("Refund amount mismatch".into()))?;
        if !seen.insert(reference.clone())
            || refund["order_id"].as_str() != Some(gateway.as_str())
            || payment_ref(&refund["cf_payment_id"]).as_deref() != Some(payment.as_str())
            || refund["refund_currency"].as_str() != Some("INR")
        {
            return Err(AppError::Conflict("Refund identity mismatch".into()));
        }
        let status = match refund["refund_status"].as_str() {
            Some("SUCCESS") => {
                successful = successful
                    .checked_add(amount)
                    .ok_or_else(|| AppError::Conflict("Refund overflow".into()))?;
                "SUCCESS"
            }
            Some("PENDING") => "PENDING",
            Some("CANCELLED") => "CANCELLED",
            Some("ONHOLD") => "ONHOLD",
            Some("FAILED" | "REJECTED") => "FAILED",
            Some("PENDING_APPROVAL") => "PENDING",
            _ => "REVIEW",
        };
        entries.push((reference, amount, status));
    }
    if successful > minor {
        return Err(AppError::Conflict("Refund total exceeds payment".into()));
    }
    let disputes = get(keys, &gateway, "/disputes").await?;
    let exceptions = provider_exceptions(&refunds, &disputes, &gateway, &payment, minor)?;
    let mut tx = state.db.begin().await?;
    sqlx::query("SELECT id FROM rmc_plants WHERE id=$1 FOR UPDATE")
        .bind(plant)
        .execute(&mut *tx)
        .await?;
    let prior: Option<String> = sqlx::query_scalar(
        "SELECT provider_payment_id FROM commercial_live_orders WHERE id=$1 FOR UPDATE",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    if prior.as_deref().is_some_and(|p| p != payment) {
        return Err(AppError::Conflict("Verified payment changed".into()));
    }
    let prior_refunds: (bool, bool) = sqlx::query_as(
        "SELECT COALESCE(bool_or(provider_payment_id<>$2),FALSE),
                COALESCE(bool_or(status IN ('SUCCESS','PENDING','ONHOLD','REVIEW')),FALSE)
         FROM commercial_live_refunds WHERE order_id=$1",
    )
    .bind(id)
    .bind(&payment)
    .fetch_one(&mut *tx)
    .await?;
    if prior_refunds.0 {
        return Err(AppError::Conflict(
            "Previously reconciled refund has a different payment identity".into(),
        ));
    }
    let exception_review =
        store_provider_exceptions(&mut tx, &gateway, &payment, &exceptions).await?;
    refunds::sync_from_list(&mut tx, &gateway, &payment, &refunds).await?;
    let review = exception_review
        || prior_refunds.1
        || entries
            .iter()
            .any(|(_, _, status)| matches!(*status, "SUCCESS" | "PENDING" | "ONHOLD" | "REVIEW"));
    // Do not activate an order whose payment was already refunded or disputed.
    if prior.is_none() && review {
        sqlx::query("UPDATE commercial_live_orders SET status='REVIEW' WHERE id=$1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    } else if prior.is_none() {
        sqlx::query("SELECT commercial_live_post_verified($1,$2)")
            .bind(id)
            .bind(&payment)
            .execute(&mut *tx)
            .await?;
    }
    for (reference, amount, status) in entries {
        let result=sqlx::query("INSERT INTO commercial_live_refunds(provider_refund_id,order_id,provider_payment_id,amount_minor,status)
            VALUES($1,$2,$3,$4,$5) ON CONFLICT(provider_refund_id) DO UPDATE SET
            status=CASE WHEN commercial_live_refunds.status='SUCCESS' THEN 'SUCCESS' ELSE EXCLUDED.status END,
            last_checked_at=clock_timestamp() WHERE commercial_live_refunds.order_id=EXCLUDED.order_id
            AND commercial_live_refunds.provider_payment_id=EXCLUDED.provider_payment_id AND commercial_live_refunds.amount_minor=EXCLUDED.amount_minor")
            .bind(reference).bind(id).bind(&payment).bind(amount).bind(status).execute(&mut *tx).await?;
        if result.rows_affected() != 1 {
            return Err(AppError::Conflict("Refund identity already bound".into()));
        }
    }
    let stored_total: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(amount_minor),0)::bigint FROM commercial_live_refunds
         WHERE order_id=$1 AND status='SUCCESS'",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    if stored_total > minor {
        return Err(AppError::Conflict(
            "Recorded refunds exceed verified payment".into(),
        ));
    }
    if prior.is_none() && successful == minor && stored_total == minor {
        // Release only an unfulfilled, fully refunded order whose complete
        // provider evidence matches the recorded ledger. A payable or merely
        // expired order remains reserved; no duplicate order can be charged.
        let checked_refs: Vec<String> = exceptions
            .iter()
            .filter(|entry| entry.kind == "REFUND")
            .map(|entry| entry.id.clone())
            .collect();
        sqlx::query("SELECT commercial_close_fully_refunded_unfulfilled($1,$2,$3)")
            .bind(id)
            .bind(&payment)
            .bind(&checked_refs)
            .execute(&mut *tx)
            .await?;
    }
    if !review && stored_total == 0 && prior.is_some() {
        // Only terminal evidence observed in this complete provider response
        // may release an existing failed-refund hold. The SQL guard preserves
        // successful refunds, unresolved instructions and all dispute holds.
        let checked_refs: Vec<String> = exceptions
            .iter()
            .filter(|entry| entry.kind == "REFUND" && !entry.requires_review)
            .map(|entry| entry.id.clone())
            .collect();
        sqlx::query("SELECT commercial_release_failed_refund_hold($1,$2)")
            .bind(id)
            .bind(&checked_refs)
            .execute(&mut *tx)
            .await?;
    }
    if review || stored_total > 0 {
        // Preserve invoices, cycle history, individual role access, and operational records.
        // A financial reviewer must resolve credit notes and unused service periods.
        sqlx::query("UPDATE commercial_live_entitlements SET refund_review=TRUE WHERE order_id=$1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO audit_logs(action,resource_type,resource_id,metadata)
            SELECT 'commercial.refund.review','commercial_order',$1,jsonb_build_object('plant_id',$2::uuid)
            WHERE NOT EXISTS(SELECT 1 FROM audit_logs WHERE action='commercial.refund.review' AND resource_id=$1)")
            .bind(id.to_string()).bind(plant).execute(&mut *tx).await?;
        sqlx::query(
            "WITH queued AS (
                INSERT INTO commercial_live_outbox(event_key,plant_id,order_id,recipient_user,recipient,subject,body)
                SELECT 'refund-review/'||id::text,plant_id,id,payer_id,billing_email,
                    'TrackMyRMC payment requires financial review',
                    'A refund or dispute event was reconciled for your order. Review the status in billing or contact support@trackmyrmc.com / +91 74982 86760. This is not a guarantee of bank settlement.'
                FROM commercial_live_orders WHERE id=$1
                ON CONFLICT(event_key) DO NOTHING RETURNING recipient_user,id,subject,body
             ) INSERT INTO notifications(user_id,title,body,notification_type,reference_id)
             SELECT recipient_user,subject,body,'commercial_refund_review',id::text FROM queued",
        )
        .bind(id)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

pub async fn status(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    let plant: Uuid = sqlx::query_scalar(
        "SELECT plant_id FROM commercial_live_orders WHERE id=$1 AND payer_id=$2",
    )
    .bind(id)
    .bind(user.user_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound("Order not found".into()))?;
    if !member(&state, &user, plant).await? {
        return Err(AppError::NotFound("Order not found".into()));
    }
    let keys = live_keys(&state)?;
    reconcile(&state, id, &keys).await?;
    let value:Value=sqlx::query_scalar("SELECT jsonb_build_object('id',o.id,'environment','production','status',o.status,
        'invoice_number',i.invoice_number,'invoice',i.snapshot,'email_status',m.state,
        'refund_review',(COALESCE(e.refund_review,FALSE) OR EXISTS(SELECT 1 FROM commercial_live_refunds r WHERE r.order_id=o.id AND r.status IN ('SUCCESS','PENDING','ONHOLD','REVIEW'))),'entitlement_activated',e.order_id IS NOT NULL,
        'refunds',COALESCE((SELECT jsonb_agg(jsonb_build_object('id',provider_refund_id,'amount_minor',amount_minor,'status',status))
            FROM commercial_live_refunds WHERE order_id=o.id),'[]'::jsonb))
        FROM commercial_live_orders o LEFT JOIN commercial_live_invoices i ON i.order_id=o.id
        LEFT JOIN commercial_live_entitlements e ON e.order_id=o.id LEFT JOIN commercial_live_outbox m ON m.event_key='invoice/'||o.id::text
        WHERE o.id=$1").bind(id).fetch_one(&state.db).await?;
    Ok((crate::auth::NO_STORE, Json(value)))
}

/// Read-only purchase history survives the checkout kill switch.
pub async fn history(
    State(state): State<AppState>,
    user: AuthUser,
    Path(plant): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    let rows: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',o.id,'sku',o.sku,'status',o.status,
            'provider',CASE WHEN o.gateway_order_id ~ '^rz[lr]_[0-9a-f]{32}$' THEN 'razorpay' ELSE 'cashfree' END,
            'amount_minor',o.amount_minor,'invoice_number',i.invoice_number,
            'email_status',m.state,'refund_review',(COALESCE(e.refund_review,FALSE) OR EXISTS(SELECT 1 FROM commercial_live_refunds r WHERE r.order_id=o.id AND r.status IN ('SUCCESS','PENDING','ONHOLD','REVIEW'))),
            'refunds',COALESCE((SELECT jsonb_agg(jsonb_build_object('id',provider_refund_id,
                'amount_minor',amount_minor,'status',status)) FROM commercial_live_refunds
                WHERE order_id=o.id),'[]'::jsonb))
         FROM commercial_live_orders o LEFT JOIN commercial_live_invoices i ON i.order_id=o.id
         LEFT JOIN commercial_live_entitlements e ON e.order_id=o.id
         LEFT JOIN commercial_live_outbox m ON m.event_key='invoice/'||o.id::text
         WHERE o.plant_id=$1 AND o.payer_id=$2 ORDER BY o.created_at DESC LIMIT 30",
    )
    .bind(plant)
    .bind(user.user_id)
    .fetch_all(&state.db)
    .await?;
    Ok((crate::auth::NO_STORE, Json(json!({"orders":rows}))))
}

/// Stored invoice retrieval does not depend on Cashfree availability, live
/// checkout flags, or continued employment at the plant. Only the payer
/// holding a valid authenticated account may retrieve the immutable record.
pub async fn invoice(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    let invoice: Value = sqlx::query_scalar(
        "SELECT i.snapshot FROM commercial_live_invoices i JOIN commercial_live_orders o ON o.id=i.order_id
         WHERE o.id=$1 AND o.payer_id=$2",
    )
    .bind(id)
    .bind(user.user_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound("Invoice not found".into()))?;
    Ok((crate::auth::NO_STORE, Json(invoice)))
}

/// Financial review is read-only; a refund event never directly transfers
/// funds, edits an invoice or deletes operational history.
pub async fn admin_review(
    State(state): State<AppState>,
    admin: crate::auth::control_center::WebAdmin,
    headers: HeaderMap,
    Path(plant): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    admin.require("plant.view")?;
    admin.require("payment.view")?;
    super::control_center_routes::require_recent_step_up(&state, &admin, &headers).await?;
    let orders: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',o.id,'status',o.status,'sku',o.sku,'amount_minor',o.amount_minor,
            'provider',CASE WHEN o.gateway_order_id ~ '^rz[lr]_[0-9a-f]{32}$' THEN 'razorpay' ELSE 'cashfree' END,
            'created_at',o.created_at,'verified_at',o.verified_at,'invoice_number',i.invoice_number,
            'refund_review',(COALESCE(e.refund_review,FALSE) OR EXISTS(SELECT 1 FROM commercial_live_refunds r WHERE r.order_id=o.id AND r.status IN ('SUCCESS','PENDING','ONHOLD','REVIEW'))),'email_status',m.state,
            'refunds',COALESCE((SELECT jsonb_agg(jsonb_build_object('id',provider_refund_id,
               'amount_minor',amount_minor,'status',status,'last_checked_at',last_checked_at))
               FROM commercial_live_refunds WHERE order_id=o.id),'[]'::jsonb))
         FROM commercial_live_orders o LEFT JOIN commercial_live_invoices i ON i.order_id=o.id
         LEFT JOIN commercial_live_entitlements e ON e.order_id=o.id
         LEFT JOIN commercial_live_outbox m ON m.event_key='invoice/'||o.id::text
         WHERE o.plant_id=$1 ORDER BY o.created_at DESC LIMIT 100",
    )
    .bind(plant)
    .fetch_all(&state.db)
    .await?;
    let registrations: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',o.id,'request_number',r.request_number,'sku',o.sku,
         'provider',CASE WHEN o.gateway_order_id ~ '^rzr_[0-9a-f]{32}$' THEN 'razorpay' ELSE 'cashfree' END,
         'amount_minor',o.amount_minor,'status',o.status,'verified_at',o.verified_at)
         FROM commercial_registration_orders o JOIN plant_owner_registration_requests r ON r.id=o.registration_id
         JOIN rmc_plants p ON p.id=$1 JOIN users u ON u.id=p.owner_id
         WHERE o.billing_email=lower(u.email) AND o.billing_phone=ltrim(u.phone,'+') AND o.status<>'LINKED'
         AND p.is_active AND u.is_active ORDER BY o.created_at DESC LIMIT 20",
    ).bind(plant).fetch_all(&state.db).await?;
    Ok((
        crate::auth::NO_STORE,
        Json(json!({"orders":orders,"registrations":registrations})),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReconcileReview {
    reason: String,
}

/// A privileged administrator can request another independent provider check.
/// This cannot create a payment, request a refund, or force a paid status.
pub async fn admin_reconcile(
    State(state): State<AppState>,
    admin: crate::auth::control_center::WebAdmin,
    headers: HeaderMap,
    Path((plant, id)): Path<(Uuid, Uuid)>,
    Json(input): Json<ReconcileReview>,
) -> Result<impl IntoResponse, AppError> {
    admin.require("plant.view")?;
    admin.require("payment.view")?;
    admin.require("plant_owners.manage")?;
    super::control_center_routes::require_recent_step_up(&state, &admin, &headers).await?;
    let reason = input.reason.trim();
    if !(10..=500).contains(&reason.chars().count()) || reason.chars().any(char::is_control) {
        return Err(AppError::BadRequest(
            "Enter a reconciliation reason of 10–500 printable characters".into(),
        ));
    }
    let keys = live_keys(&state)?;
    let mut tx = state.db.begin().await?;
    let existing: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM commercial_live_orders WHERE plant_id=$1 AND id=$2 FOR UPDATE",
    )
    .bind(plant)
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    if existing.is_none() {
        return Err(AppError::NotFound("Commercial order not found".into()));
    }
    // A short durable lease prevents repeat provider calls across replicas.
    let changed = sqlx::query(
        "UPDATE commercial_live_orders SET next_reconcile_at=clock_timestamp()+INTERVAL '2 minutes'
         WHERE id=$1 AND plant_id=$2
         AND NOT EXISTS(SELECT 1 FROM audit_logs WHERE action='commercial.admin.reconcile'
             AND resource_id=$1::uuid::text AND created_at>clock_timestamp()-INTERVAL '30 seconds')",
    )
    .bind(id)
    .bind(plant)
    .execute(&mut *tx)
    .await?;
    if changed.rows_affected() != 1 {
        return Err(AppError::Conflict(
            "A reconciliation was recently requested. Refresh the records.".into(),
        ));
    }
    sqlx::query(
        "INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
         VALUES($1,'commercial.admin.reconcile','commercial_order',$2,$3)",
    )
    .bind(admin.user_id)
    .bind(id.to_string())
    .bind(json!({"plant_id":plant,"reason":reason}))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    reconcile(&state, id, &keys).await?;
    Ok((crate::auth::NO_STORE, Json(json!({"success":true}))))
}

// Registration checkout is independently gated. The registration token is
// not an account JWT and cannot authorize any operational API.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegistrationProof {
    token: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegistrationCheckout {
    token: String,
    sku: String,
    catalog_version: i64,
    terms_version: String,
    accepted: bool,
}

fn registration_digest(token: &str) -> Result<String, AppError> {
    if token.len() != 48 || !token.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(AppError::Unauthorized(
            "Verify your registration email again".into(),
        ));
    }
    Ok(crate::services::auth_service::challenge_digest(token))
}

async fn registration_id(state: &AppState, token: &str) -> Result<Uuid, AppError> {
    let digest = registration_digest(token)?;
    sqlx::query_scalar(
        "SELECT r.id FROM commercial_onboarding_sessions s
         JOIN plant_owner_registration_requests r ON r.id=s.registration_id
         WHERE s.token_hash=$1 AND s.expires_at>clock_timestamp()
         AND s.email=r.email AND r.status IN ('PENDING','CONTACTED')
         AND NOT EXISTS(SELECT 1 FROM users WHERE lower(email)=s.email)",
    )
    .bind(digest)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::Unauthorized("Verify your registration email again".into()))
}

async fn registration_summary(
    state: &AppState,
    registration: Uuid,
) -> Result<Option<Value>, AppError> {
    Ok(sqlx::query_scalar(
        "SELECT jsonb_build_object('id',id,'sku',sku,'amount_minor',amount_minor,'status',status,
         'catalog_version',catalog_version,'terms_version',terms_version,'terms_url',terms_url,
         'refund_url',refund_url,'verified_at',verified_at,
         'provider',CASE WHEN gateway_order_id ~ '^rzr_[0-9a-f]{32}$' THEN 'razorpay' ELSE 'cashfree' END)
         FROM commercial_registration_orders WHERE registration_id=$1",
    )
    .bind(registration)
    .fetch_optional(&state.db)
    .await?)
}

pub async fn registration_context(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<RegistrationProof>,
) -> Result<impl IntoResponse, AppError> {
    web_origin(&headers)?;
    let id = registration_id(&state, &input.token).await?;
    let existing = registration_summary(&state, id).await?;
    let catalog = read_catalog(&state).await?;
    let packages: Vec<Value> = [
        "ESSENTIAL_1M",
        "PROFESSIONAL_3M",
        "BUSINESS_6M",
        "ENTERPRISE_12M",
    ]
    .iter()
    .map(|sku| json!({"sku":sku,"amount_minor":catalog.price(sku)}))
    .collect();
    let merchant = if flag("COMMERCIAL_REGISTRATION_CHECKOUT_ENABLED") {
        merchant(&state).ok()
    } else {
        None
    };
    let available = merchant.is_some();
    let seller = merchant.map(|m| {
        json!({"name":m.seller,"address":m.address,
        "terms_version":m.terms_version,"terms_url":m.terms_url,"refund_url":m.refund_url})
    });
    Ok((
        crate::auth::NO_STORE,
        Json(json!({"environment":"production",
        "payment_available":available,"catalog_version":catalog.version,"packages":packages,
        "merchant":seller,"order":existing,"provider":selected_provider()?,"account_activated":false})),
    ))
}

pub async fn registration_checkout(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<RegistrationCheckout>,
) -> Result<impl IntoResponse, AppError> {
    web_origin(&headers)?;
    if !flag("COMMERCIAL_REGISTRATION_CHECKOUT_ENABLED") || !input.accepted {
        return Err(blocked());
    }
    let seller = merchant(&state)?;
    let keys = live_keys(&state)?;
    let digest = registration_digest(&input.token)?;
    let mut tx = state.db.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(184,20261211)")
        .execute(&mut *tx)
        .await?;
    let lead = sqlx::query(
        "SELECT r.id,r.email,r.whatsapp_number,r.business_name,r.business_address
         FROM commercial_onboarding_sessions s JOIN plant_owner_registration_requests r ON r.id=s.registration_id
         WHERE s.token_hash=$1 AND s.expires_at>clock_timestamp() AND s.email=r.email
         AND r.status IN ('PENDING','CONTACTED')
         AND NOT EXISTS(SELECT 1 FROM users WHERE lower(email)=s.email)
         FOR UPDATE OF r,s",
    ).bind(digest).fetch_optional(&mut *tx).await?
        .ok_or_else(|| AppError::Unauthorized("Verify your registration email again".into()))?;
    let registration: Uuid = lead.get("id");
    let existing = sqlx::query(
        "SELECT * FROM commercial_registration_orders WHERE registration_id=$1 FOR UPDATE",
    )
    .bind(registration)
    .fetch_optional(&mut *tx)
    .await?;
    let id = if let Some(row) = existing {
        if row.get::<String, _>("status") != "PENDING"
            || row.get::<String, _>("sku") != input.sku
            || row.get::<i64, _>("catalog_version") != input.catalog_version
            || row.get::<String, _>("terms_version") != input.terms_version
        {
            return Err(AppError::Conflict(
                "Resume the original registration order or contact support".into(),
            ));
        }
        row.get::<Uuid, _>("id")
    } else {
        let catalog: CommercialCatalog = sqlx::query_as(
            "SELECT version,prices FROM commercial_catalog_versions ORDER BY version DESC LIMIT 1",
        )
        .fetch_one(&mut *tx)
        .await?;
        if !matches!(
            input.sku.as_str(),
            "ESSENTIAL_1M" | "PROFESSIONAL_3M" | "BUSINESS_6M" | "ENTERPRISE_12M"
        ) || catalog.version != input.catalog_version
            || seller.terms_version != input.terms_version
        {
            return Err(AppError::Conflict(
                "Refresh the current registration package and terms".into(),
            ));
        }
        let minor = catalog
            .price(&input.sku)
            .ok_or_else(|| AppError::BadRequest("Unknown registration package".into()))?;
        let id = Uuid::new_v4();
        sqlx::query("INSERT INTO commercial_registration_orders(id,registration_id,gateway_order_id,catalog_version,sku,amount_minor,
            seller_name,seller_address,billing_name,billing_address,billing_email,billing_phone,terms_version,terms_url,refund_url)
            VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15)")
            .bind(id).bind(registration).bind(if selected_provider()? == "razorpay" { format!("rzr_{}",id.simple()) } else { format!("trmc_reg_{}",id.simple()) }).bind(catalog.version)
            .bind(&input.sku).bind(minor).bind(&seller.seller).bind(&seller.address)
            .bind(lead.get::<String,_>("business_name")).bind(lead.get::<String,_>("business_address"))
            .bind(lead.get::<String,_>("email")).bind(lead.get::<String,_>("whatsapp_number"))
            .bind(&seller.terms_version).bind(&seller.terms_url).bind(&seller.refund_url)
            .execute(&mut *tx).await?;
        id
    };
    tx.commit().await?;
    let mut tx = state.db.begin().await?;
    let row = sqlx::query("SELECT * FROM commercial_registration_orders WHERE id=$1 FOR UPDATE")
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    if row.get::<String, _>("status") != "PENDING" {
        return Err(AppError::Conflict(
            "Registration order requires reconciliation".into(),
        ));
    }
    let gateway: String = row.get("gateway_order_id");
    let minor: i64 = row.get("amount_minor");
    let session = if let Some(session) = row.get::<Option<String>, _>("session_id") {
        if razorpay::is_order(&gateway) {
            razorpay::checkout_key()?;
        } else {
            require_cashfree(&keys)?;
        }
        session
    } else if razorpay::is_order(&gateway) {
        let session = razorpay::create_session(&gateway, minor).await?;
        sqlx::query("UPDATE commercial_registration_orders SET session_id=$2 WHERE id=$1")
            .bind(id)
            .bind(&session)
            .execute(&mut *tx)
            .await?;
        session
    } else {
        require_cashfree(&keys)?;
        let response = cashfree_sandbox::http()?.post(format!("{API}/orders"))
            .header("x-client-id",&keys.0).header("x-client-secret",&keys.1).header("x-api-version",VERSION)
            .header("x-idempotency-key",id.to_string()).json(&json!({"order_id":gateway,"order_amount":minor as f64/100.0,
            "order_currency":"INR","customer_details":{"customer_id":registration.to_string(),
            "customer_phone":row.get::<String,_>("billing_phone"),"customer_email":row.get::<String,_>("billing_email")}}))
            .send().await.map_err(|_| AppError::Conflict("Provider response uncertain; resume the same registration order".into()))?;
        if !response.status().is_success() {
            return Err(AppError::Conflict(
                "Provider order unavailable; reconcile before retrying".into(),
            ));
        }
        let value: Value = response
            .json()
            .await
            .map_err(|_| AppError::Conflict("Invalid provider order response".into()))?;
        if !order_matches(&value, &gateway, minor) {
            return Err(AppError::Conflict("Provider order mismatch".into()));
        }
        let session = value["payment_session_id"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 2048)
            .ok_or_else(|| AppError::Conflict("Hosted checkout session unavailable".into()))?
            .to_owned();
        sqlx::query("UPDATE commercial_registration_orders SET session_id=$2 WHERE id=$1")
            .bind(id)
            .bind(&session)
            .execute(&mut *tx)
            .await?;
        session
    };
    tx.commit().await?;
    Ok((
        crate::auth::NO_STORE,
        Json(checkout_response(id, &gateway, &session, minor)?),
    ))
}

async fn reconcile_registration(
    state: &AppState,
    id: Uuid,
    keys: &(String, String),
) -> Result<(), AppError> {
    let row = sqlx::query("SELECT gateway_order_id,amount_minor,status,linked_order_id,session_id FROM commercial_registration_orders WHERE id=$1")
        .bind(id).fetch_one(&state.db).await?;
    if let Some(linked) = row.get::<Option<Uuid>, _>("linked_order_id") {
        return reconcile(state, linked, keys).await;
    }
    let gateway: String = row.get("gateway_order_id");
    let minor: i64 = row.get("amount_minor");
    if razorpay::is_order(&gateway) {
        let session = if let Some(session) = row.get::<Option<String>, _>("session_id") {
            session
        } else {
            let Some(recovered) = razorpay::recover_session(&gateway, minor).await? else {
                return Ok(());
            };
            sqlx::query(
                "UPDATE commercial_registration_orders SET session_id=$2 WHERE id=$1 AND session_id IS NULL",
            )
            .bind(id)
            .bind(&recovered)
            .execute(&state.db)
            .await?;
            let saved: Option<String> = sqlx::query_scalar(
                "SELECT session_id FROM commercial_registration_orders WHERE id=$1",
            )
            .bind(id)
            .fetch_one(&state.db)
            .await?;
            if saved.as_deref() != Some(recovered.as_str()) {
                return Err(AppError::Conflict("Provider order identity changed".into()));
            }
            recovered
        };
        razorpay::assert_session(&gateway, &session).await?;
    }
    let order = get(keys, &gateway, "").await?;
    if !order_matches(&order, &gateway, minor) {
        return Err(AppError::Conflict(
            "Registration provider order mismatch".into(),
        ));
    }
    if order["order_status"].as_str() != Some("PAID") {
        if order["order_status"].as_str() == Some("EXPIRED") {
            sqlx::query("UPDATE commercial_registration_orders SET status='REVIEW' WHERE id=$1 AND status='PENDING'")
                .bind(id).execute(&state.db).await?;
        }
        return Ok(());
    }
    let payments = get(keys, &gateway, "/payments").await?;
    let mut matches: Vec<_> = payments
        .as_array()
        .ok_or_else(|| AppError::Conflict("Payment list unavailable".into()))?
        .iter()
        .filter(|p| {
            p["order_id"].as_str() == Some(gateway.as_str())
                && p["payment_status"].as_str() == Some("SUCCESS")
                && p["payment_currency"].as_str() == Some("INR")
                && amount_matches(&p["payment_amount"], minor)
        })
        .filter_map(|p| payment_ref(&p["cf_payment_id"]))
        .collect();
    matches.sort();
    matches.dedup();
    if matches.len() != 1 {
        return Err(AppError::Conflict(
            "Registration payment identity requires review".into(),
        ));
    }
    let payment = matches
        .pop()
        .ok_or_else(|| AppError::Conflict("Registration payment unavailable".into()))?;
    // Any non-terminal or successful refund or unresolved dispute is held.
    let refunds = get(keys, &gateway, "/refunds").await?;
    let disputes = get(keys, &gateway, "/disputes").await?;
    let exceptions = provider_exceptions(&refunds, &disputes, &gateway, &payment, minor)?;
    let mut tx = state.db.begin().await?;
    let current = sqlx::query("SELECT registration_id,status,provider_payment_id FROM commercial_registration_orders WHERE id=$1 FOR UPDATE")
        .bind(id).fetch_one(&mut *tx).await?;
    if current.get::<String, _>("status") == "LINKED" {
        return Ok(());
    }
    if current
        .get::<Option<String>, _>("provider_payment_id")
        .as_deref()
        .is_some_and(|p| p != payment)
    {
        return Err(AppError::Conflict(
            "Registration payment identity changed".into(),
        ));
    }
    let review = store_provider_exceptions(&mut tx, &gateway, &payment, &exceptions).await?;
    refunds::sync_from_list(&mut tx, &gateway, &payment, &refunds).await?;
    let status = if review {
        "REVIEW"
    } else {
        "PAID_AWAITING_APPROVAL"
    };
    sqlx::query("UPDATE commercial_registration_orders SET status=$2,provider_payment_id=$3,
        verified_at=COALESCE(verified_at,clock_timestamp()),next_reconcile_at=clock_timestamp()+INTERVAL '1 hour' WHERE id=$1")
        .bind(id).bind(status).bind(&payment).execute(&mut *tx).await?;
    if !review {
        sqlx::query("WITH queued AS (
            INSERT INTO commercial_live_outbox(event_key,registration_id,recipient,subject,body)
            SELECT 'registration-paid/'||o.id::text,o.registration_id,o.billing_email,
                'TrackMyRMC registration payment received',
                'Payment verified for registration '||r.request_number||'. Amount INR '||
                to_char(o.amount_minor::numeric/100,'FM999999990.00')||
                '. Plant approval is still required. This acknowledgement is not a tax invoice or account activation. Support: support@trackmyrmc.com / +91 74982 86760.'
            FROM commercial_registration_orders o JOIN plant_owner_registration_requests r ON r.id=o.registration_id
            WHERE o.id=$1 ON CONFLICT(event_key) DO NOTHING RETURNING registration_id
        ) INSERT INTO notifications(user_id,title,body,notification_type,reference_id)
        SELECT u.id,'Paid Plant Owner registration','Verified registration payment awaits plant review.',
            'plant_owner_registration',q.registration_id::text FROM queued q CROSS JOIN users u
            WHERE u.role='central_admin' AND u.is_active")
            .bind(id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

pub async fn registration_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<RegistrationProof>,
) -> Result<impl IntoResponse, AppError> {
    web_origin(&headers)?;
    let registration = registration_id(&state, &input.token).await?;
    let id: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM commercial_registration_orders WHERE registration_id=$1",
    )
    .bind(registration)
    .fetch_optional(&state.db)
    .await?;
    if let Some(id) = id {
        let keys = live_keys(&state)?;
        reconcile_registration(&state, id, &keys).await?;
    }
    Ok((
        crate::auth::NO_STORE,
        Json(
            json!({"order":registration_summary(&state,registration).await?,"account_activated":false}),
        ),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LinkRegistrationPayment {
    order_id: Uuid,
    reason: String,
}

/// Link only an independently verified, unrefunded first payment to the
/// explicitly selected approved plant and its exact registered owner.
pub async fn admin_link_registration(
    State(state): State<AppState>,
    admin: crate::auth::control_center::WebAdmin,
    headers: HeaderMap,
    Path(plant): Path<Uuid>,
    Json(input): Json<LinkRegistrationPayment>,
) -> Result<impl IntoResponse, AppError> {
    admin.require("plant.view")?;
    admin.require("payment.view")?;
    admin.require("plant_owners.manage")?;
    super::control_center_routes::require_recent_step_up(&state, &admin, &headers).await?;
    let reason = input.reason.trim();
    if !(10..=500).contains(&reason.chars().count()) || reason.chars().any(char::is_control) {
        return Err(AppError::BadRequest(
            "Enter a reason of 10–500 printable characters".into(),
        ));
    }
    let keys = live_keys(&state)?;
    // First check exact identity before making a provider request.
    let matched: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM commercial_registration_orders o
         JOIN rmc_plants p ON p.id=$1 JOIN users u ON u.id=p.owner_id
         WHERE o.id=$2 AND o.billing_email=lower(u.email) AND o.billing_phone=ltrim(u.phone,'+')
         AND p.is_active AND u.is_active AND u.work_email_verified_at IS NOT NULL
         AND u.role IN ('owner','plant_owner')
         AND EXISTS(SELECT 1 FROM plant_listing_requests r WHERE r.plant_id=p.id AND r.status='APPROVED'))",
    ).bind(plant).bind(input.order_id).fetch_one(&state.db).await?;
    if !matched {
        return Err(AppError::NotFound(
            "Matching verified plant owner registration not found".into(),
        ));
    }
    reconcile_registration(&state, input.order_id, &keys).await?;
    let mut tx = state.db.begin().await?;
    let owner: Uuid = sqlx::query_scalar(
        "SELECT u.id FROM rmc_plants p JOIN users u ON u.id=p.owner_id
         WHERE p.id=$1 AND p.is_active AND u.is_active AND u.work_email_verified_at IS NOT NULL
         AND u.role IN ('owner','plant_owner')
         AND EXISTS(SELECT 1 FROM plant_listing_requests r WHERE r.plant_id=p.id AND r.status='APPROVED')
         AND NOT EXISTS(SELECT 1 FROM play_review_fixtures f WHERE f.plant_id=p.id OR f.user_id=u.id)
         FOR UPDATE OF p,u",
    ).bind(plant).fetch_optional(&mut *tx).await?
        .ok_or_else(|| AppError::Conflict("Verified approved plant owner required".into()))?;
    let order = sqlx::query(
        "SELECT o.id,o.status,o.linked_order_id,o.registration_id FROM commercial_registration_orders o
         JOIN users u ON u.id=$2 WHERE o.id=$1 AND o.billing_email=lower(u.email)
         AND o.billing_phone=ltrim(u.phone,'+') FOR UPDATE OF o",
    ).bind(input.order_id).bind(owner).fetch_optional(&mut *tx).await?
        .ok_or_else(|| AppError::NotFound("Registration payment does not match this owner".into()))?;
    if let Some(linked) = order.get::<Option<Uuid>, _>("linked_order_id") {
        let same: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM commercial_live_orders WHERE id=$1 AND plant_id=$2)",
        )
        .bind(linked)
        .bind(plant)
        .fetch_one(&mut *tx)
        .await?;
        if !same {
            return Err(AppError::Conflict(
                "Payment already linked to another plant".into(),
            ));
        }
        return Ok((
            crate::auth::NO_STORE,
            Json(json!({"success":true,"order_id":linked})),
        ));
    }
    if order.get::<String, _>("status") != "PAID_AWAITING_APPROVAL" {
        return Err(AppError::Conflict(
            "Registration payment is not confirmed or requires financial review".into(),
        ));
    }
    let has_orders: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM commercial_live_orders WHERE plant_id=$1)")
            .bind(plant)
            .fetch_one(&mut *tx)
            .await?;
    if has_orders {
        return Err(AppError::Conflict(
            "Plant already has commercial payment history; manual review required".into(),
        ));
    }
    let linked = Uuid::new_v4();
    sqlx::query("INSERT INTO commercial_live_orders(id,plant_id,payer_id,request_key,gateway_order_id,catalog_version,
        sku,amount_minor,seller_name,seller_address,tax_mode,billing_name,billing_address,billing_email,billing_phone,
        terms_version,terms_url,refund_url,accepted_at,created_at,session_id)
        SELECT $2,$3,$4,'registration/'||id::text,gateway_order_id,catalog_version,sku,amount_minor,seller_name,seller_address,
        'UNREGISTERED_APPROVED',billing_name,billing_address,billing_email,billing_phone,terms_version,terms_url,refund_url,
        accepted_at,created_at,session_id FROM commercial_registration_orders WHERE id=$1")
        .bind(input.order_id).bind(linked).bind(plant).bind(owner).execute(&mut *tx).await?;
    sqlx::query(
        "UPDATE commercial_registration_orders SET status='LINKED',linked_order_id=$2 WHERE id=$1",
    )
    .bind(input.order_id)
    .bind(linked)
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE plant_owner_registration_requests SET status='CLOSED',reviewed_by=$2,reviewed_at=NOW(),
        review_reason=$3,updated_at=NOW() WHERE id=$1")
        .bind(order.get::<Uuid,_>("registration_id")).bind(admin.user_id).bind(reason).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
        VALUES($1,'commercial.registration.link','commercial_order',$2,$3)",
    )
    .bind(admin.user_id)
    .bind(linked.to_string())
    .bind(json!({"plant_id":plant,"registration_order_id":input.order_id,"reason":reason}))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    // Same Cashfree order, never a second charge. Independent verification
    // is mandatory before issuing the existing invoice/entitlement.
    reconcile(&state, linked, &keys).await?;
    Ok((
        crate::auth::NO_STORE,
        Json(json!({"success":true,"order_id":linked})),
    ))
}

pub async fn tick_registration_reconcile(state: &AppState) -> Result<(), AppError> {
    let Ok(keys) = live_keys(state) else {
        return Ok(());
    };
    let id: Option<Uuid> = sqlx::query_scalar("WITH due AS (
        SELECT id FROM commercial_registration_orders WHERE status<>'LINKED' AND next_reconcile_at<=clock_timestamp()
        ORDER BY next_reconcile_at,id LIMIT 1 FOR UPDATE SKIP LOCKED)
        UPDATE commercial_registration_orders o SET next_reconcile_at=clock_timestamp()+INTERVAL '2 minutes'
        FROM due WHERE o.id=due.id RETURNING o.id")
        .fetch_optional(&state.db).await?;
    if let Some(id) = id {
        reconcile_registration(state, id, &keys).await?;
    }
    Ok(())
}

pub async fn webhook(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, AppError> {
    let keys = live_keys(&state)?;
    require_cashfree(&keys)?;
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
        .or_else(|| event["data"]["refund"]["order_id"].as_str())
        .or_else(|| event["data"]["dispute"]["order_details"]["order_id"].as_str())
        .or_else(|| event["data"]["order_details"]["order_id"].as_str())
        .ok_or_else(|| AppError::BadRequest("Missing provider order ID".into()))?;
    if razorpay::is_order(gateway) {
        return Err(AppError::BadRequest("Provider order mismatch".into()));
    }
    let id: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM commercial_live_orders WHERE gateway_order_id=$1")
            .bind(gateway)
            .fetch_optional(&state.db)
            .await?;
    if let Some(id) = id {
        reconcile(&state, id, &keys).await?;
    } else if gateway.starts_with("trmc_reg_") {
        let registration: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM commercial_registration_orders WHERE gateway_order_id=$1",
        )
        .bind(gateway)
        .fetch_optional(&state.db)
        .await?;
        if let Some(id) = registration {
            reconcile_registration(&state, id, &keys).await?;
        }
    }
    Ok(Json(json!({"accepted":true})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RazorpayProof {
    id: Uuid,
    razorpay_order_id: String,
    razorpay_payment_id: String,
    razorpay_signature: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RazorpayRegistrationProof {
    token: String,
    id: Uuid,
    razorpay_order_id: String,
    razorpay_payment_id: String,
    razorpay_signature: String,
}

async fn verify_razorpay_proof(
    gateway: &str,
    session: Option<String>,
    order: &str,
    payment: &str,
    signature: &str,
) -> Result<(), AppError> {
    if !razorpay::is_order(gateway) || session.as_deref() != Some(order) {
        return Err(AppError::BadRequest(
            "Razorpay order identity mismatch".into(),
        ));
    }
    razorpay::verify_checkout(order, payment, signature)?;
    razorpay::assert_session(gateway, order).await
}

pub async fn razorpay_verify(
    State(state): State<AppState>,
    user: AuthUser,
    headers: HeaderMap,
    Json(input): Json<RazorpayProof>,
) -> Result<impl IntoResponse, AppError> {
    web_origin(&headers)?;
    let keys = live_keys(&state)?;
    let row=sqlx::query("SELECT plant_id,gateway_order_id,session_id FROM commercial_live_orders WHERE id=$1 AND payer_id=$2")
        .bind(input.id).bind(user.user_id).fetch_optional(&state.db).await?
        .ok_or_else(||AppError::NotFound("Commercial order unavailable".into()))?;
    if !member(&state, &user, row.get("plant_id")).await? {
        return Err(AppError::NotFound("Commercial order unavailable".into()));
    }
    verify_razorpay_proof(
        &row.get::<String, _>("gateway_order_id"),
        row.get("session_id"),
        &input.razorpay_order_id,
        &input.razorpay_payment_id,
        &input.razorpay_signature,
    )
    .await?;
    reconcile(&state, input.id, &keys).await?;
    let payment: Option<String> =
        sqlx::query_scalar("SELECT provider_payment_id FROM commercial_live_orders WHERE id=$1")
            .bind(input.id)
            .fetch_one(&state.db)
            .await?;
    Ok((
        crate::auth::NO_STORE,
        Json(json!({"id":input.id,"signature_verified":true,
        "payment_verified":payment.as_deref()==Some(input.razorpay_payment_id.as_str())})),
    ))
}

pub async fn razorpay_registration_verify(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<RazorpayRegistrationProof>,
) -> Result<impl IntoResponse, AppError> {
    web_origin(&headers)?;
    let keys = live_keys(&state)?;
    let registration = registration_id(&state, &input.token).await?;
    let row=sqlx::query("SELECT gateway_order_id,session_id FROM commercial_registration_orders WHERE id=$1 AND registration_id=$2")
        .bind(input.id).bind(registration).fetch_optional(&state.db).await?
        .ok_or_else(||AppError::NotFound("Registration payment unavailable".into()))?;
    verify_razorpay_proof(
        &row.get::<String, _>("gateway_order_id"),
        row.get("session_id"),
        &input.razorpay_order_id,
        &input.razorpay_payment_id,
        &input.razorpay_signature,
    )
    .await?;
    reconcile_registration(&state, input.id, &keys).await?;
    let payment: Option<String> = sqlx::query_scalar(
        "SELECT provider_payment_id FROM commercial_registration_orders WHERE id=$1",
    )
    .bind(input.id)
    .fetch_one(&state.db)
    .await?;
    Ok((
        crate::auth::NO_STORE,
        Json(json!({"id":input.id,"signature_verified":true,
        "payment_verified":payment.as_deref()==Some(input.razorpay_payment_id.as_str()),"account_activated":false})),
    ))
}

pub async fn razorpay_webhook(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, AppError> {
    live_keys(&state)?;
    razorpay::keys()?;
    let signature = headers
        .get("x-razorpay-signature")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !razorpay::verify_webhook(&body, signature) {
        return Err(AppError::Unauthorized(
            "Invalid Razorpay webhook signature".into(),
        ));
    }
    let event: Value = serde_json::from_slice(&body)
        .map_err(|_| AppError::BadRequest("Invalid webhook".into()))?;
    let payload = &event["payload"];
    let event_type = event["event"].as_str().unwrap_or("");
    let supported = matches!(
        event_type,
        "order.paid"
            | "payment.captured"
            | "payment.failed"
            | "refund.created"
            | "refund.processed"
            | "refund.failed"
            | "payment.dispute.created"
            | "payment.dispute.won"
            | "payment.dispute.lost"
            | "payment.dispute.closed"
            | "payment.dispute.accepted"
            | "payment.dispute.under_review"
    );
    if !supported {
        return Ok(Json(json!({"accepted":true})));
    }
    let order = payload["order"]["entity"]["id"]
        .as_str()
        .or_else(|| payload["payment"]["entity"]["order_id"].as_str());
    let payment = payload["refund"]["entity"]["payment_id"]
        .as_str()
        .or_else(|| payload["dispute"]["entity"]["payment_id"].as_str())
        .or_else(|| payload["payment"]["entity"]["id"].as_str());
    if order.is_some_and(|v| !razorpay::provider_id(v, "order_"))
        || payment.is_some_and(|v| !razorpay::provider_id(v, "pay_"))
        || (order.is_none() && payment.is_none())
    {
        return Err(AppError::BadRequest("Invalid provider identity".into()));
    }
    // Acknowledge only after the signed event has been durably recorded.
    // No provider network call or entitlement mutation occurs on this path.
    use sha2::{Digest, Sha256};
    let digest = hex::encode(Sha256::digest(&body));
    sqlx::query(
        "INSERT INTO commercial_razorpay_webhook_inbox
         (event_digest,event_type,provider_order_id,provider_payment_id)
         VALUES($1,$2,$3,$4) ON CONFLICT(event_digest) DO NOTHING",
    )
    .bind(digest)
    .bind(event_type)
    .bind(order)
    .bind(payment)
    .execute(&state.db)
    .await?;
    Ok(Json(json!({"accepted":true})))
}

async fn reconcile_razorpay_event(
    state: &AppState,
    keys: &(String, String),
    order: Option<String>,
    payment: Option<String>,
) -> Result<(), AppError> {
    let order = match order {
        Some(id) => id,
        None => {
            let payment = payment
                .as_deref()
                .ok_or_else(|| AppError::Conflict("Missing provider payment identity".into()))?;
            razorpay::payment_order(payment).await?
        }
    };
    let id: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM commercial_live_orders WHERE session_id=$1
        AND gateway_order_id ~ '^rz[lr]_[0-9a-f]{32}$'",
    )
    .bind(&order)
    .fetch_optional(&state.db)
    .await?;
    if let Some(id) = id {
        return reconcile(state, id, keys).await;
    }
    let id: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM commercial_registration_orders WHERE session_id=$1
        AND gateway_order_id ~ '^rzr_[0-9a-f]{32}$' AND status<>'LINKED'",
    )
    .bind(&order)
    .fetch_optional(&state.db)
    .await?;
    if let Some(id) = id {
        return reconcile_registration(state, id, keys).await;
    }
    // A valid event may arrive before the checkout session is committed.
    // Preserve it for bounded retries rather than acknowledge it as processed.
    Err(AppError::Conflict("Provider order not yet bound".into()))
}

async fn tick_razorpay_webhooks(state: &AppState, keys: &(String, String)) -> Result<(), AppError> {
    if razorpay::keys().is_err() {
        return Ok(());
    }
    let lease = Uuid::new_v4();
    let row = sqlx::query(
        "WITH due AS (
            SELECT event_digest FROM commercial_razorpay_webhook_inbox
            WHERE completed_at IS NULL AND attempts<20 AND next_attempt_at<=clock_timestamp()
            ORDER BY next_attempt_at,received_at,event_digest LIMIT 1 FOR UPDATE SKIP LOCKED
         )
         UPDATE commercial_razorpay_webhook_inbox i SET attempts=i.attempts+1,
             lease_token=$1,next_attempt_at=clock_timestamp()+INTERVAL '5 minutes'
         FROM due WHERE i.event_digest=due.event_digest
         RETURNING i.event_digest,i.provider_order_id,i.provider_payment_id,i.attempts",
    )
    .bind(lease)
    .fetch_optional(&state.db)
    .await?;
    let Some(row) = row else {
        return Ok(());
    };
    let digest: String = row.get("event_digest");
    let attempts: i32 = row.get("attempts");
    let order: Option<String> = row.get("provider_order_id");
    let payment: Option<String> = row.get("provider_payment_id");
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(120),
        reconcile_razorpay_event(state, keys, order, payment),
    )
    .await;
    if matches!(result, Ok(Ok(()))) {
        sqlx::query(
            "UPDATE commercial_razorpay_webhook_inbox SET completed_at=clock_timestamp(),
             lease_token=NULL WHERE event_digest=$1 AND lease_token=$2",
        )
        .bind(&digest)
        .bind(lease)
        .execute(&state.db)
        .await?;
    } else {
        let delay = 15_i64 * 2_i64.pow(attempts.clamp(0, 8) as u32);
        sqlx::query(
            "UPDATE commercial_razorpay_webhook_inbox SET lease_token=NULL,
             next_attempt_at=clock_timestamp()+make_interval(secs=>$3::double precision)
             WHERE event_digest=$1 AND lease_token=$2",
        )
        .bind(&digest)
        .bind(lease)
        .bind(delay as f64)
        .execute(&state.db)
        .await?;
        tracing::warn!("Razorpay webhook reconciliation deferred");
    }
    Ok(())
}

/// Reconcile with a lease so concurrent workers cannot continually duplicate calls.
/// A checkout kill switch does not disable reconciliation of existing payments.
pub async fn tick_reconcile(state: &AppState) -> Result<(), AppError> {
    let Ok(keys) = live_keys(state) else {
        return Ok(());
    };
    if tick_razorpay_webhooks(state, &keys).await.is_err() {
        tracing::warn!("Razorpay webhook inbox requires review");
    }
    let id:Option<Uuid>=sqlx::query_scalar("WITH due AS (SELECT id FROM commercial_live_orders
        WHERE next_reconcile_at<=clock_timestamp() ORDER BY next_reconcile_at,id LIMIT 1 FOR UPDATE SKIP LOCKED)
        UPDATE commercial_live_orders o SET next_reconcile_at=clock_timestamp()+CASE WHEN o.status IN ('VERIFIED','REFUNDED_UNFULFILLED')
        THEN INTERVAL '1 hour' ELSE INTERVAL '2 minutes' END FROM due WHERE o.id=due.id RETURNING o.id")
        .fetch_optional(&state.db).await?;
    if let Some(id) = id {
        reconcile(state, id, &keys).await?;
    }
    Ok(())
}
