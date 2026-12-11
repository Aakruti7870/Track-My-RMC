use crate::{
    auth::{middleware::check_role, AuthUser},
    error::AppError,
    state::AppState,
};
use axum::{
    extract::{Path, Query, State},
    response::IntoResponse,
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::Row;
use uuid::Uuid;

fn require_subscription_tools(state: &AppState) -> Result<(), AppError> {
    if state.config.environment == "production" {
        return Err(AppError::NotFound(
            "Plant subscription tools are unavailable".into(),
        ));
    }
    Ok(())
}

async fn get_user_plant_id(state: &AppState, auth_user: &AuthUser) -> Result<Uuid, AppError> {
    if auth_user.role == "owner" || auth_user.role == "plant_owner" {
        let plant_id: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM rmc_plants WHERE owner_id = $1 AND is_active = TRUE LIMIT 1",
        )
        .bind(auth_user.user_id)
        .fetch_optional(&state.db)
        .await?;
        if let Some(id) = plant_id {
            return Ok(id);
        }
    }
    let plant_id: Option<Uuid> = sqlx::query_scalar(
        "SELECT plant_id FROM plant_staff WHERE user_id = $1 AND is_active = TRUE LIMIT 1",
    )
    .bind(auth_user.user_id)
    .fetch_optional(&state.db)
    .await?;

    plant_id.ok_or_else(|| AppError::Forbidden("No active plant found for this user".to_string()))
}

pub async fn get_plan_context(
    State(state): State<AppState>,
    auth_user: AuthUser,
) -> Result<impl IntoResponse, AppError> {
    require_subscription_tools(&state)?;
    check_role(&auth_user, &["owner", "plant_owner", "admin"])?;

    let plant_rows=sqlx::query("SELECT p.id,p.name,p.address_line AS address,p.city,NULL::text AS taluka,p.district,p.state FROM rmc_plants p WHERE p.is_active=TRUE AND ((p.owner_id=$1 AND $2 IN ('owner','plant_owner')) OR EXISTS(SELECT 1 FROM plant_staff ps WHERE ps.plant_id=p.id AND ps.user_id=$1 AND ps.is_active=TRUE)) ORDER BY p.name").bind(auth_user.user_id).bind(&auth_user.role).fetch_all(&state.db).await?;
    let mut plants_json = Vec::new();
    for p in plant_rows {
        let pid: Uuid = p.get("id");
        let name: String = p.get("name");
        let address: Option<String> = p.get("address");
        let city: Option<String> = p.get("city");
        let taluka: Option<String> = p.get("taluka");
        let district: Option<String> = p.get("district");
        let state_val: Option<String> = p.get("state");

        // Fetch active premium plan if any
        let premium_row = sqlx::query(
            r#"
            SELECT s.status, p.plan_code, s.current_period_end
            FROM plant_plan_subscriptions s
            INNER JOIN plant_subscription_plans p ON p.id = s.plan_id
            WHERE s.plant_id = $1 AND s.status = 'ACTIVE' AND s.current_period_end > NOW()
            ORDER BY s.current_period_end DESC LIMIT 1
            "#,
        )
        .bind(pid)
        .fetch_optional(&state.db)
        .await?;

        let premium_val = premium_row.map(|r| {
            let status: String = r.get("status");
            let plan: String = r.get("plan_code");
            let ends_at: chrono::DateTime<chrono::Utc> = r.get("current_period_end");
            json!({
                "status": status,
                "plan": plan,
                "ends_at": ends_at.to_rfc3339(),
                "activation_mode": "ONLINE_PAYMENT"
            })
        });

        plants_json.push(json!({
            "id": pid,
            "name": name,
            "address": address,
            "city": city,
            "taluka": taluka,
            "district": district,
            "state": state_val,
            "premium": premium_val,
            "promotion": null
        }));
    }

    Ok(Json(json!({
        "role": auth_user.role,
        "plants": plants_json,
        "promotion_prices": {
            "7": 499,
            "15": 899,
            "30": 1499,
            "90": 3999
        },
        "premium_plans": {
            "STARTER": { "months": 1, "price": 1999 },
            "GROWTH": { "months": 1, "price": 4999 },
            "ENTERPRISE": { "months": 1, "price": 9999 }
        }
    })))
}

#[derive(Debug, Deserialize, Serialize)]
pub struct PlanQuotePayload {
    pub plant_id: Option<Uuid>,
    pub product: Option<String>,
    pub duration_days: Option<i32>,
    pub premium_plan: Option<String>,
    pub promo_code: Option<String>,
}

pub async fn quote_plan(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Json(payload): Json<PlanQuotePayload>,
) -> Result<impl IntoResponse, AppError> {
    require_subscription_tools(&state)?;
    check_role(&auth_user, &["owner", "plant_owner", "admin"])?;

    let product = payload
        .product
        .unwrap_or_else(|| "PREMIUM".to_string())
        .to_uppercase();
    let (base_price, plan_name) = if product == "PROMOTION" {
        let days = payload.duration_days.unwrap_or(30);
        let p = match days {
            7 => 499.0,
            15 => 899.0,
            90 => 3999.0,
            _ => 1499.0,
        };
        (p, format!("PROMOTION_{}D", days))
    } else {
        let plan = payload
            .premium_plan
            .unwrap_or_else(|| "GROWTH".to_string())
            .to_uppercase();
        let p = match plan.as_str() {
            "ENTERPRISE" => 9999.0,
            "STARTER" => 1999.0,
            _ => 4999.0,
        };
        (p, plan)
    };

    let mut discount: f64 = 0.0_f64;
    if let Some(code) = &payload.promo_code {
        let c = code.trim().to_uppercase();
        if c == "LAUNCH50" {
            discount = base_price * 0.50_f64;
        } else if c == "ANNUAL20" {
            discount = base_price * 0.20_f64;
        }
    }

    let payable = (base_price - discount).max(0.0_f64);

    Ok(Json(json!({
        "product": product,
        "plan": plan_name,
        "price": base_price,
        "discount": discount,
        "payable": payable,
        "promo_code": payload.promo_code
    })))
}

#[derive(Debug, Deserialize, Serialize)]
pub struct ValidatePromoPayload {
    pub promo_code: String,
}

pub async fn validate_promo_code(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Json(payload): Json<ValidatePromoPayload>,
) -> Result<impl IntoResponse, AppError> {
    require_subscription_tools(&state)?;
    check_role(&auth_user, &["owner", "plant_owner", "admin"])?;
    let code = payload.promo_code.trim().to_uppercase();
    if code == "LAUNCH50" {
        Ok(Json(
            json!({ "valid": true, "discount_percent": 50, "description": "Launch Offer 50% Off" }),
        ))
    } else if code == "ANNUAL20" {
        Ok(Json(
            json!({ "valid": true, "discount_percent": 20, "description": "Annual Subscription 20% Off" }),
        ))
    } else {
        Ok(Json(
            json!({ "valid": false, "message": "Invalid or expired promo code" }),
        ))
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct ActivatePlanPayload {
    pub plant_id: Option<Uuid>,
    pub product: Option<String>,
    pub duration_days: Option<i32>,
    pub premium_plan: Option<String>,
    pub promo_code: Option<String>,
    pub activation_mode: Option<String>,
}

pub async fn activate_plan(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Json(payload): Json<ActivatePlanPayload>,
) -> Result<Json<serde_json::Value>, AppError> {
    check_role(&auth_user, &["owner", "plant_owner", "admin"])?;
    let plant = match payload.plant_id {
        Some(id) => id,
        None => get_user_plant_id(&state, &auth_user).await?,
    };
    super::business_routes::ensure_plant_staff_or_owner(&state, &auth_user, plant).await?;
    Err(AppError::Conflict("Verified payment-provider checkout is not configured; no payment or subscription was activated".into()))
}

#[derive(Debug, Deserialize)]
pub struct PaymentHistoryQuery {
    pub plant_id: Option<Uuid>,
}

pub async fn list_payment_history(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Query(q): Query<PaymentHistoryQuery>,
) -> Result<impl IntoResponse, AppError> {
    check_role(&auth_user, &["owner", "plant_owner", "admin"])?;

    let target_plant = match q.plant_id {
        Some(id) => id,
        None => get_user_plant_id(&state, &auth_user).await?,
    };

    super::business_routes::ensure_plant_staff_or_owner(&state, &auth_user, target_plant).await?;
    let rows = sqlx::query(
        r#"
        SELECT id, order_number, amount, gateway_order_id, payment_status, paid_at, created_at
        FROM plant_plan_payments
        WHERE plant_id = $1
        ORDER BY created_at DESC
        "#,
    )
    .bind(target_plant)
    .fetch_all(&state.db)
    .await?;

    let payments: Vec<_> = rows
        .into_iter()
        .map(|r| {
            let id: Uuid = r.get("id");
            let order_number: String = r.get("order_number");
            let amount: bigdecimal::BigDecimal = r.get("amount");
            let gateway_order_id: Option<String> = r.get("gateway_order_id");
            let payment_status: String = r.get("payment_status");
            let paid_at: Option<chrono::DateTime<chrono::Utc>> = r.get("paid_at");
            let created_at: chrono::DateTime<chrono::Utc> = r.get("created_at");
            json!({
                "id": id,
                "order_number": order_number,
                "amount": amount,
                "gateway_order_id": gateway_order_id,
                "payment_status": payment_status,
                "paid_at": paid_at,
                "created_at": created_at
            })
        })
        .collect();

    Ok(Json(json!({ "success": true, "payments": payments })))
}

pub async fn get_payment_order_status(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path(order_number): Path<String>,
) -> Result<impl IntoResponse, AppError> {
    let pay = sqlx::query(
        "SELECT id, plant_id, order_number, amount, payment_status, paid_at FROM plant_plan_payments WHERE order_number = $1",
    )
    .bind(&order_number)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound("Payment order not found".to_string()))?;

    super::business_routes::ensure_plant_staff_or_owner(&state, &auth_user, pay.get("plant_id"))
        .await?;
    let id: Uuid = pay.get("id");
    let ord_num: String = pay.get("order_number");
    let amount: bigdecimal::BigDecimal = pay.get("amount");
    let payment_status: String = pay.get("payment_status");

    Ok(Json(json!({
        "order_number": ord_num,
        "status": payment_status,
        "product": null,
        "plan": null,
        "payable": amount,
        "activation_id": id
    })))
}

// Read-only lifecycle view. It never creates an entitlement or accepts payment.
// A plant's stable UUID, not its owner's email or a device-local timer, is the
// billing scope. An expired subscription does not deactivate or delete a plant.
pub async fn get_lifecycle(
    State(state): State<AppState>,
    auth_user: AuthUser,
) -> Result<impl IntoResponse, AppError> {
    let role = auth_user.role.as_str();
    if role == "driver"
        || (!matches!(role, "owner" | "plant_owner")
            && role != "admin"
            && !super::staff_lifecycle::ROLES.contains(&role))
    {
        return Err(AppError::Forbidden(
            "Plant billing is for owners and active plant staff".into(),
        ));
    }
    let rows: Vec<serde_json::Value> = sqlx::query_scalar(
        r#"
        SELECT jsonb_build_object(
            'plant_id', p.id,
            'plant_name', p.name,
            'server_now', NOW(),
            'subscription', CASE WHEN s.id IS NULL THEN NULL ELSE
                jsonb_build_object(
                    'id', s.id, 'plan_code', s.plan_code, 'name', s.plan_name,
                    'starts_at', s.current_period_start, 'ends_at', s.current_period_end,
                    'status', CASE
                        WHEN s.status = 'CANCELLED' THEN 'CANCELLED'
                        WHEN s.current_period_end <= NOW() THEN 'EXPIRED'
                        WHEN s.status = 'ACTIVE' AND s.current_period_start > NOW() THEN 'SCHEDULED'
                        ELSE s.status
                    END,
                    'days_remaining', CASE WHEN s.status = 'ACTIVE'
                        AND s.current_period_start <= NOW()
                        THEN GREATEST(0, CEIL(EXTRACT(EPOCH FROM (s.current_period_end - NOW())) / 86400))::bigint
                        ELSE 0 END
                ) END,
            'promotion_cycle', jsonb_build_object(
                'cycle_number', COALESCE(pc.cycle_number, 1)
                    + CASE WHEN pc.used_count = 3 THEN 1 ELSE 0 END,
                'used_days', CASE WHEN pc.used_count = 3 THEN '[]'::jsonb
                    ELSE COALESCE(pc.used_days, '[]'::jsonb) END,
                'available_days', CASE WHEN pc.used_count = 3 THEN '[7,15,30]'::jsonb
                    ELSE to_jsonb(ARRAY(
                        SELECT d FROM unnest(ARRAY[7,15,30]) AS durations(d)
                        WHERE NOT (COALESCE(pc.used_days, '[]'::jsonb) @> jsonb_build_array(d))
                        ORDER BY d
                    )) END
            ),
            'promotion', CASE WHEN pr.id IS NULL THEN NULL ELSE
                jsonb_build_object(
                    'status', CASE WHEN pr.status = 'ACTIVE' AND pr.ends_at <= NOW()
                        THEN 'EXPIRED' WHEN pr.status = 'ACTIVE' AND pr.starts_at > NOW()
                        THEN 'SCHEDULED' ELSE pr.status END,
                    'radius_km', pr.radius_km, 'starts_at', pr.starts_at, 'ends_at', pr.ends_at
                ) END
        )
        FROM rmc_plants p
        LEFT JOIN LATERAL (
            SELECT sub.id, sub.status, sub.current_period_start, sub.current_period_end,
                   plan.plan_code, plan.name AS plan_name
            FROM plant_plan_subscriptions sub
            JOIN plant_subscription_plans plan ON plan.id = sub.plan_id
            WHERE sub.plant_id = p.id
            ORDER BY CASE WHEN sub.status = 'ACTIVE'
                AND sub.current_period_start <= NOW() AND sub.current_period_end > NOW()
                THEN 0 ELSE 1 END,
                sub.current_period_end DESC, sub.id DESC
            LIMIT 1
        ) s ON TRUE
        LEFT JOIN plant_promotions pr ON pr.plant_id = p.id
        LEFT JOIN LATERAL (
            SELECT purchase.cycle_number, COUNT(*) AS used_count,
                   jsonb_agg(purchase.duration_days ORDER BY purchase.duration_days) AS used_days
            FROM plant_promotion_cycle_purchases purchase
            WHERE purchase.plant_id = p.id
            GROUP BY purchase.cycle_number
            ORDER BY purchase.cycle_number DESC
            LIMIT 1
        ) pc ON TRUE
        WHERE p.is_active AND (
            ($2 IN ('owner', 'plant_owner') AND p.owner_id = $1)
            OR EXISTS (
                SELECT 1 FROM plant_staff ps
                WHERE ps.plant_id = p.id AND ps.user_id = $1 AND ps.role = $2
                    AND ps.is_active AND ps.removed_at IS NULL
                    AND ps.employment_status = 'ACTIVE'
            )
        )
        ORDER BY p.name, p.id
        "#,
    )
    .bind(auth_user.user_id)
    .bind(role)
    .fetch_all(&state.db)
    .await?;
    Ok((
        crate::auth::NO_STORE,
        Json(json!({
            "plants": rows,
            "checkout_available": false,
            "support_phone": "+91 74982 86760",
            "support_email": "support@trackmyrmc.com"
        })),
    ))
}

// Commercial catalog is authoritative for display and isolated test checkout.
#[derive(sqlx::FromRow)]
pub(super) struct CommercialCatalog {
    pub version: i64,
    pub prices: Vec<i64>,
}

impl CommercialCatalog {
    pub fn price(&self, sku: &str) -> Option<i64> {
        let index = match sku {
            "ESSENTIAL_1M" => 0,
            "PROFESSIONAL_3M" => 1,
            "BUSINESS_6M" => 2,
            "ENTERPRISE_12M" => 3,
            "PROMOTION_7D" => 4,
            "PROMOTION_15D" => 5,
            "PROMOTION_30D" => 6,
            _ => return None,
        };
        self.prices.get(index).copied()
    }
}

pub(super) async fn read_catalog(state: &AppState) -> Result<CommercialCatalog, AppError> {
    Ok(sqlx::query_as(
        "SELECT version,prices FROM commercial_catalog_versions ORDER BY version DESC LIMIT 1",
    )
    .fetch_one(&state.db)
    .await?)
}

/// Published display prices are not an authorization to collect money.
pub async fn get_launch_catalog(
    State(state): State<AppState>,
) -> Result<impl IntoResponse, AppError> {
    let catalog = read_catalog(&state).await?;
    let monthly_minor = catalog.price("ESSENTIAL_1M").expect("validated catalog");
    let plans: Vec<_> = [
        ("ESSENTIAL_1M", "Essential Monthly", "1 month", 1_i64, 0),
        (
            "PROFESSIONAL_3M",
            "Professional Quarterly",
            "3 months",
            3,
            0,
        ),
        ("BUSINESS_6M", "Business Plus", "6 months", 6, 0),
        (
            "ENTERPRISE_12M",
            "Enterprise 360 Annual",
            "12 months",
            12,
            3,
        ),
    ]
    .into_iter()
    .map(|(sku, name, duration, months, multi_role_accounts)| {
        let amount_minor = catalog.price(sku).expect("catalog SKU");
        let reference_minor = monthly_minor * months;
        let savings_minor = reference_minor - amount_minor;
        json!({
            "sku": sku, "name": name, "duration": duration, "days": 0,
            "months": months, "amount_minor": amount_minor,
            "multi_role_accounts": multi_role_accounts,
            "monthly_reference_minor": reference_minor,
            "savings_minor": savings_minor,
            // Integer division deliberately floors the advertised percentage.
            "savings_percent": savings_minor * 100 / reference_minor
        })
    })
    .collect();
    Ok((
        crate::auth::NO_STORE,
        Json(json!({
            "catalog_version": catalog.version,
            "currency": "INR",
            "checkout_available": false,
            "price_basis": "PER_PLANT_PREPAID",
            "tax_policy": "ADDITIONAL_WHERE_APPLICABLE",
            "plans": plans,
            "promotions": [
                {"sku":"PROMOTION_7D","days":7,"amount_minor":catalog.price("PROMOTION_7D")},
                {"sku":"PROMOTION_15D","days":15,"amount_minor":catalog.price("PROMOTION_15D")},
                {"sku":"PROMOTION_30D","days":30,"amount_minor":catalog.price("PROMOTION_30D")}
            ]
        })),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublishCommercialCatalog {
    expected_version: i64,
    prices: [i64; 7],
    reason: String,
}

pub async fn publish_catalog(
    State(state): State<AppState>,
    admin: crate::auth::control_center::WebAdmin,
    headers: axum::http::HeaderMap,
    Json(body): Json<PublishCommercialCatalog>,
) -> Result<impl IntoResponse, AppError> {
    admin.require("plant_owners.manage")?;
    admin.require("plant.view")?;
    super::control_center_routes::require_recent_step_up(&state, &admin, &headers).await?;
    let reason = body.reason.trim();
    if !(10..=500).contains(&reason.chars().count())
        || reason.chars().any(char::is_control)
        || body.expected_version < 1
        || body.prices.iter().any(|p| !(100..=100_000_000).contains(p))
        || !(body.prices[0]..=body.prices[0] * 3).contains(&body.prices[1])
        || !(body.prices[1]..=body.prices[0] * 6).contains(&body.prices[2])
        || !(body.prices[2]..=body.prices[0] * 12).contains(&body.prices[3])
        || body.prices[5] < body.prices[4]
        || body.prices[6] < body.prices[5]
    {
        return Err(AppError::BadRequest(
            "Invalid prices, version or audit reason".into(),
        ));
    }
    let mut tx = state.db.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(184,20261211)")
        .execute(&mut *tx)
        .await?;
    let current: CommercialCatalog = sqlx::query_as(
        "SELECT version,prices FROM commercial_catalog_versions ORDER BY version DESC LIMIT 1",
    )
    .fetch_one(&mut *tx)
    .await?;
    if current.version != body.expected_version {
        return Err(AppError::Conflict(
            "Pricing changed. Reload the current catalog.".into(),
        ));
    }
    let next = current
        .version
        .checked_add(1)
        .ok_or_else(|| AppError::Conflict("Catalog version limit reached".into()))?;
    sqlx::query(
        "INSERT INTO commercial_catalog_versions(version,prices,created_by,reason)
         VALUES($1,$2,$3,$4)",
    )
    .bind(next)
    .bind(body.prices.as_slice())
    .bind(admin.user_id)
    .bind(reason)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
         VALUES($1,'commercial_catalog.publish','commercial_catalog',$2,$3)",
    )
    .bind(admin.user_id)
    .bind(next.to_string())
    .bind(
        json!({"previous_version":current.version,"previous_prices":current.prices,
        "new_prices":body.prices,"reason":reason,"checkout_available":false}),
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok((
        crate::auth::NO_STORE,
        Json(json!({"catalog_version":next,"checkout_available":false})),
    ))
}
