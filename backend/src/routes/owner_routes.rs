use crate::{
    auth::{middleware::check_role, AuthUser},
    error::AppError,
    models::plant::CreatePlantRequest,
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

/// Lists only the plants visible to the authenticated account. This matches
/// the frontend's /master/my-plants selector without granting cross-plant access.
pub async fn my_plants(
    State(state): State<AppState>,
    auth_user: AuthUser,
) -> Result<impl IntoResponse, AppError> {
    let plants: Vec<_> = assigned_plants(&state, &auth_user)
        .await?
        .into_iter()
        .map(|(id, name, city)| json!({ "id": id, "name": name, "city": city }))
        .collect();

    Ok(Json(json!({ "success": true, "plants": plants })))
}

pub(super) async fn assigned_plants(
    state: &AppState,
    auth_user: &AuthUser,
) -> Result<Vec<(Uuid, String, String)>, AppError> {
    let sql = match auth_user.role.as_str() {
        "owner" | "plant_owner" => {
            "SELECT id, name, city FROM rmc_plants
             WHERE owner_id = $1 AND is_active
             ORDER BY name, id"
        }
        "driver" => {
            "SELECT p.id, p.name, p.city FROM rmc_plants p WHERE p.is_active AND (
                EXISTS (SELECT 1 FROM driver_employment_profiles ep WHERE ep.plant_id = p.id
                        AND ep.driver_id = $1 AND ep.is_active AND ep.released_at IS NULL
                        AND ep.employment_status = 'ACTIVE')
                OR EXISTS (SELECT 1 FROM transit_mixers tm WHERE tm.plant_id = p.id AND tm.driver_id = $1)
             ) ORDER BY p.name, p.id"
        }
        role if super::staff_module_permissions::STAFF_ROLES.contains(&role) => {
            "SELECT p.id, p.name, p.city FROM rmc_plants p
             JOIN plant_staff ps ON ps.plant_id = p.id JOIN users u ON u.id = ps.user_id
             WHERE ps.user_id = $1 AND ps.role = u.role AND ps.is_active AND ps.removed_at IS NULL
               AND ps.employment_status = 'ACTIVE' AND p.is_active
             ORDER BY p.name, p.id"
        }
        _ => return Err(AppError::Forbidden("Plant staff access required".into())),
    };
    Ok(sqlx::query_as(sql)
        .bind(auth_user.user_id)
        .fetch_all(&state.db)
        .await?)
}

pub async fn list_owner_plants(
    State(state): State<AppState>,
    auth_user: AuthUser,
) -> Result<impl IntoResponse, AppError> {
    check_role(&auth_user, &["owner", "plant_owner", "admin"])?;

    let plants=sqlx::query_as::<_,crate::models::plant::RmcPlant>("SELECT p.* FROM rmc_plants p WHERE p.is_active AND (p.owner_id=$1 OR ($2='admin' AND EXISTS(SELECT 1 FROM plant_staff ps WHERE ps.plant_id=p.id AND ps.user_id=$1 AND ps.role='admin' AND ps.is_active=TRUE AND ps.removed_at IS NULL AND ps.employment_status='ACTIVE'))) ORDER BY p.created_at DESC")
      .bind(auth_user.user_id).bind(&auth_user.role).fetch_all(&state.db).await?;

    Ok(Json(json!({ "success": true, "plants": plants })))
}

/// Compatibility endpoint: additional plants require reviewed onboarding.
/// An operational Owner/Admin session cannot issue approved ownership.
pub async fn create_plant(
    State(_state): State<AppState>,
    _auth_user: AuthUser,
    Json(_req): Json<CreatePlantRequest>,
) -> Result<Json<serde_json::Value>, AppError> {
    Err(AppError::Forbidden(
        "Submit plant onboarding for Control Center approval before creating an owned plant".into(),
    ))
}

pub async fn get_billing_overview(
    State(state): State<AppState>,
    auth_user: AuthUser,
) -> Result<impl IntoResponse, AppError> {
    check_role(&auth_user, &["owner", "plant_owner", "admin"])?;

    let active_mixers:i64=sqlx::query_scalar("SELECT COUNT(*) FROM transit_mixers tm JOIN rmc_plants p ON p.id=tm.plant_id WHERE p.is_active AND tm.status<>'inactive' AND (p.owner_id=$1 OR ($2='admin' AND EXISTS(SELECT 1 FROM plant_staff ps WHERE ps.plant_id=p.id AND ps.user_id=$1 AND ps.role='admin' AND ps.is_active=TRUE AND ps.removed_at IS NULL AND ps.employment_status='ACTIVE')))").bind(auth_user.user_id).bind(&auth_user.role).fetch_one(&state.db).await?;
    let monthly_volume_m3:f64=sqlx::query_scalar("SELECT COALESCE(SUM(o.total_quantity_m3),0)::DOUBLE PRECISION FROM orders o JOIN rmc_plants p ON p.id=o.plant_id WHERE p.is_active AND o.created_at>=date_trunc('month',CURRENT_DATE) AND (p.owner_id=$1 OR ($2='admin' AND EXISTS(SELECT 1 FROM plant_staff ps WHERE ps.plant_id=p.id AND ps.user_id=$1 AND ps.role='admin' AND ps.is_active=TRUE AND ps.removed_at IS NULL AND ps.employment_status='ACTIVE')))").bind(auth_user.user_id).bind(&auth_user.role).fetch_one(&state.db).await?;

    Ok(Json(json!({
        "success": true,
        "plan": "not_configured",
        "credits_remaining": null,
        "active_mixers": active_mixers,
        "monthly_volume_m3": monthly_volume_m3
    })))
}

pub(crate) async fn visible_plant_ids(
    state: &AppState,
    user: &AuthUser,
) -> Result<Vec<Uuid>, AppError> {
    sqlx::query_scalar("SELECT p.id FROM rmc_plants p WHERE p.is_active AND (p.owner_id=$1 OR ($2='admin' AND EXISTS(SELECT 1 FROM plant_staff ps WHERE ps.plant_id=p.id AND ps.user_id=$1 AND ps.role='admin' AND ps.is_active AND ps.removed_at IS NULL AND ps.employment_status='ACTIVE'))) ORDER BY p.id")
        .bind(user.user_id).bind(&user.role).fetch_all(&state.db).await.map_err(AppError::from)
}

async fn admin_permitted_plants(
    state: &AppState,
    user: &AuthUser,
    module_key: &str,
) -> Result<Vec<Uuid>, AppError> {
    let mut plants = visible_plant_ids(state, user).await?;
    if user.role == "admin" {
        let allowed = match plants.as_slice() {
            [plant] => super::staff_module_permissions::viewable_modules(state, user, *plant)
                .await?
                .contains(module_key),
            _ => false,
        };
        if !allowed {
            plants.clear();
        }
    }
    Ok(plants)
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum BusinessPeriod {
    #[default]
    ThisMonth,
    LastMonth,
}

#[derive(Deserialize)]
pub struct BusinessSummaryQuery {
    #[serde(default)]
    period: BusinessPeriod,
}

pub async fn business_summary(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path(plant_id): Path<Uuid>,
    Query(query): Query<BusinessSummaryQuery>,
) -> Result<Json<serde_json::Value>, AppError> {
    check_role(&auth_user, &["owner", "plant_owner"])?;
    let last_month = matches!(query.period, BusinessPeriod::LastMonth);
    let summary: serde_json::Value = sqlx::query_scalar(
        r#"
        WITH clock AS (
            SELECT (now() AT TIME ZONE 'Asia/Kolkata')::date AS today
        ), period AS (
            SELECT CASE WHEN $3 THEN (date_trunc('month', today::timestamp) - interval '1 month')::date
                        ELSE date_trunc('month', today::timestamp)::date END AS starts_on,
                   CASE WHEN $3 THEN date_trunc('month', today::timestamp)::date ELSE today + 1 END AS ends_before
            FROM clock
        )
        SELECT jsonb_build_object(
            'starts_on', period.starts_on, 'ends_on', period.ends_before - 1,
            'invoices_issued', invoice_totals.issued,
            'invoiced_sales', invoice_totals.subtotal::text,
            'invoice_balance', invoice_totals.balance::text,
            'purchase_receipts', purchase_totals.receipts,
            'purchases_total', purchase_totals.total::text,
            'customer_payments', payment_totals.received::text,
            'recorded_expenses', expense_totals.total::text
        )
        FROM rmc_plants plant CROSS JOIN period
        CROSS JOIN LATERAL (
            SELECT count(*) AS issued, coalesce(sum(i.subtotal_amount), 0) AS subtotal,
                   coalesce(sum(greatest(i.total_amount - coalesce(paid.amount, 0), 0)), 0) AS balance
            FROM plant_invoices i
            LEFT JOIN LATERAL (
                SELECT sum(pay.amount) AS amount FROM plant_payments pay
                WHERE pay.invoice_id = i.id AND pay.plant_id = plant.id AND pay.payment_date < period.ends_before
            ) paid ON TRUE
            WHERE i.plant_id = plant.id AND i.invoice_date >= period.starts_on AND i.invoice_date < period.ends_before
              AND i.status IN ('ISSUED', 'PARTIALLY_PAID', 'PAID')
        ) invoice_totals
        CROSS JOIN LATERAL (
            SELECT count(*) AS receipts, coalesce(sum(r.total_amount), 0) AS total
            FROM purchase_receipts r
            WHERE r.plant_id = plant.id AND r.receipt_date >= period.starts_on AND r.receipt_date < period.ends_before
        ) purchase_totals
        CROSS JOIN LATERAL (
            SELECT coalesce(sum(pay.amount), 0) AS received FROM plant_payments pay
            WHERE pay.plant_id = plant.id AND pay.payment_date >= period.starts_on AND pay.payment_date < period.ends_before
        ) payment_totals
        CROSS JOIN LATERAL (
            SELECT coalesce(sum(e.amount), 0) AS total FROM plant_expenses e
            WHERE e.plant_id = plant.id AND e.expense_date >= period.starts_on AND e.expense_date < period.ends_before
        ) expense_totals
        WHERE plant.id = $1 AND plant.owner_id = $2 AND plant.is_active
        "#,
    )
    .bind(plant_id)
    .bind(auth_user.user_id)
    .bind(last_month)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound("Active plant not found in your plants".into()))?;

    Ok(Json(summary))
}

pub async fn get_owner_home(
    State(state): State<AppState>,
    auth_user: AuthUser,
) -> Result<impl IntoResponse, AppError> {
    check_role(&auth_user, &["owner", "plant_owner", "admin"])?;
    let ids = visible_plant_ids(&state, &auth_user).await?;
    let plants:Vec<serde_json::Value>=sqlx::query_scalar("SELECT jsonb_build_object('id',id,'name',name) FROM rmc_plants WHERE id=ANY($1) ORDER BY name,id").bind(&ids).fetch_all(&state.db).await?;
    let cards:serde_json::Value=sqlx::query_scalar(r#"WITH reporting AS (
        SELECT (NOW() AT TIME ZONE 'Asia/Kolkata')::date AS today,
           date_trunc('day', NOW() AT TIME ZONE 'Asia/Kolkata') AS midnight
      )
      SELECT jsonb_build_object(
        'pending_approvals',(SELECT count(*) FROM orders WHERE plant_id=ANY($1) AND lower(status)='pending'),
        'todays_orders',(SELECT count(*) FROM orders WHERE plant_id=ANY($1) AND delivery_date=reporting.today AND lower(status) NOT IN('draft','cancelled','rejected')),
        'ordered_qty',(SELECT coalesce(sum(total_quantity_m3),0)::double precision FROM orders WHERE plant_id=ANY($1) AND delivery_date=reporting.today AND lower(status) NOT IN('draft','cancelled','rejected')),
        'dispatched_qty',(SELECT coalesce(sum(l.quantity_m3),0)::double precision FROM order_loads l JOIN orders o ON o.id=l.order_id WHERE o.plant_id=ANY($1) AND l.dispatched_at>=(reporting.midnight AT TIME ZONE 'Asia/Kolkata') AND l.dispatched_at<((reporting.midnight+INTERVAL '1 day') AT TIME ZONE 'Asia/Kolkata')),
        'delivered_qty',(SELECT coalesce(sum(d.delivered_quantity),0)::double precision FROM proof_of_deliveries d JOIN order_loads l ON l.id=d.load_id JOIN orders o ON o.id=l.order_id WHERE o.plant_id=ANY($1) AND d.delivered_at>=(reporting.midnight AT TIME ZONE 'Asia/Kolkata') AND d.delivered_at<((reporting.midnight+INTERVAL '1 day') AT TIME ZONE 'Asia/Kolkata')),
        'dispatched_loads',(SELECT count(*) FROM order_loads l JOIN orders o ON o.id=l.order_id WHERE o.plant_id=ANY($1) AND l.dispatched_at>=(reporting.midnight AT TIME ZONE 'Asia/Kolkata') AND l.dispatched_at<((reporting.midnight+INTERVAL '1 day') AT TIME ZONE 'Asia/Kolkata')),
        'active_staff',(SELECT count(DISTINCT user_id) FROM plant_staff WHERE plant_id=ANY($1) AND is_active=TRUE),
        'plant_attendance_today',(SELECT count(*) FROM workforce_attendance wa WHERE wa.plant_id=ANY($1) AND wa.attendance_date=reporting.today AND wa.check_in_time IS NOT NULL),
        'plant_expenses_today',(SELECT count(*) FROM plant_expenses e WHERE e.plant_id=ANY($1) AND e.expense_date=reporting.today),
        'active_mixers',(SELECT count(*) FROM transit_mixers WHERE plant_id=ANY($1) AND status IN('dispatched','in_transit','pouring'))
    ) FROM reporting"#).bind(&ids).fetch_one(&state.db).await?;
    let query=format!("{} WHERE o.plant_id=ANY($1) AND lower(o.status)='pending' ORDER BY o.created_at,o.id LIMIT 50",crate::services::order_service::MOBILE_ORDER_SELECT);
    let pending: Vec<serde_json::Value> = sqlx::query_scalar(&query)
        .bind(&ids)
        .fetch_all(&state.db)
        .await?;
    let received:f64=sqlx::query_scalar("SELECT coalesce(sum(amount),0)::double precision FROM plant_payments WHERE plant_id=ANY($1) AND invoice_id IS NOT NULL AND payment_date>=date_trunc('month',CURRENT_DATE)::date").bind(&ids).fetch_one(&state.db).await?;
    Ok(Json(
        json!({"plant_count":plants.len(),"plants":plants,"cards":cards,"pending_orders":pending,"window_date":(chrono::Utc::now() + chrono::TimeDelta::minutes(330)).date_naive(),"kpis":{"total_plants":ids.len(),"pending_orders":cards["pending_approvals"],"in_transit_mixers":cards["active_mixers"],"month_revenue":received}}),
    ))
}

/// Optional filters retain the legacy 500-record response for existing callers.
/// The owner dashboard opts into bounded 30-record pages. All predicates are
/// parameterized and remain inside the original owner/admin plant boundary.
#[derive(Debug, Default, Deserialize)]
pub struct OwnerOrderQuery {
    limit: Option<i64>,
    offset: Option<i64>,
    status: Option<String>,
    q: Option<String>,
    date_from: Option<chrono::NaiveDate>,
    date_to: Option<chrono::NaiveDate>,
    plant_id: Option<Uuid>,
    grade: Option<String>,
    today: Option<bool>,
}

fn owner_order_states(status: &str) -> Result<Vec<String>, AppError> {
    let states: &[&str] = match status {
        "all" | "" => &[],
        "pending" => &["pending"],
        "processing" => &[
            "confirmed",
            "accepted",
            "scheduled",
            "in_production",
            "produced",
            "production_complete",
            "tm_assigned",
            "driver_assigned",
            "ready_to_dispatch",
            "dispatched",
            "in_transit",
            "en_route",
            "at_site",
            "pouring",
            "unloading",
            "pod_pending",
        ],
        "delivered" => &["completed", "delivered"],
        "cancelled" => &["cancelled", "rejected"],
        "draft" => &["draft"],
        _ => return Err(AppError::BadRequest("Unsupported order filter".into())),
    };
    Ok(states.iter().map(|state| (*state).to_string()).collect())
}

pub async fn list_owner_orders(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Query(filters): Query<OwnerOrderQuery>,
) -> Result<impl IntoResponse, AppError> {
    check_role(&auth_user, &["owner", "plant_owner", "admin"])?;
    let limit = filters.limit.unwrap_or(500).clamp(1, 500);
    let offset = filters.offset.unwrap_or(0).max(0);
    let statuses = owner_order_states(filters.status.as_deref().unwrap_or("all"))?;
    if filters
        .date_from
        .zip(filters.date_to)
        .is_some_and(|(from, to)| from > to)
    {
        return Err(AppError::BadRequest("Invalid delivery date range".into()));
    }
    let plants = admin_permitted_plants(&state, &auth_user, "dispatch_queue").await?;
    let search = filters.q.unwrap_or_default().trim().to_lowercase();
    // strpos treats percent/underscore literally, unlike an unescaped LIKE query.
    let query = format!(
        r#"{} WHERE
        o.plant_id=ANY($1)
        AND (cardinality($2::text[])=0 OR lower(o.status)=ANY($2))
        AND ($3='' OR strpos(lower(concat_ws(' ',o.order_number,u.full_name,s.name,s.address_line)), $3)>0)
        AND ($4::date IS NULL OR o.delivery_date >= $4)
        AND ($5::date IS NULL OR o.delivery_date <= $5)
        AND ($6::uuid IS NULL OR o.plant_id=$6)
        AND ($7::text IS NULL OR lower(o.concrete_grade)=lower($7))
        AND (NOT $8::boolean OR o.delivery_date=(NOW() AT TIME ZONE 'Asia/Kolkata')::date)
        ORDER BY o.created_at DESC,o.id DESC LIMIT $9 OFFSET $10"#,
        crate::services::order_service::MOBILE_ORDER_SELECT
    );
    let mut orders: Vec<serde_json::Value> = sqlx::query_scalar(&query)
        .bind(&plants)
        .bind(&statuses)
        .bind(&search)
        .bind(filters.date_from)
        .bind(filters.date_to)
        .bind(filters.plant_id)
        .bind(filters.grade.filter(|grade| !grade.trim().is_empty()))
        .bind(filters.today.unwrap_or(false))
        .bind(limit + 1)
        .bind(offset)
        .fetch_all(&state.db)
        .await?;
    let has_more = orders.len() > limit as usize;
    orders.truncate(limit as usize);
    Ok(Json(
        json!({"success":true,"orders":orders,"has_more":has_more,"limit":limit,"offset":offset}),
    ))
}

#[cfg(test)]
mod owner_dashboard_tests {
    use super::owner_order_states;

    #[test]
    fn processing_excludes_pending_and_terminal_states() {
        let states = owner_order_states("processing").unwrap();
        for status in [
            "confirmed",
            "in_production",
            "produced",
            "in_transit",
            "pouring",
        ] {
            assert!(states.iter().any(|state| state == status));
        }
        for status in ["pending", "completed", "delivered", "cancelled", "rejected"] {
            assert!(!states.iter().any(|state| state == status));
        }
        assert!(owner_order_states("unknown").is_err());
    }
}

pub async fn approve_order(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path(order_id): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    check_role(&auth_user, &["owner", "plant_owner", "admin"])?;

    super::loads_routes::ensure_order_access(&state, &auth_user, order_id, false).await?;
    super::staff_module_permissions::require_order(
        &state,
        &auth_user,
        order_id,
        "dispatch_queue",
        super::staff_module_permissions::Action::Edit,
    )
    .await?;
    let mut tx = state.db.begin().await?;
    crate::services::customer_order::require_order_kyc(&mut tx, order_id).await?;
    let (current, preference): (String, Option<String>) =
        sqlx::query_as("SELECT status,preferred_payment_mode FROM orders WHERE id=$1 FOR UPDATE")
            .bind(order_id)
            .fetch_one(&mut *tx)
            .await?;
    if preference.is_some() {
        return Err(AppError::Conflict(
            "Use plant-approved payment offer before confirming this order".into(),
        ));
    }
    if current != "confirmed" && current != "pending" {
        return Err(AppError::Conflict(
            "Only a pending order can be reviewed".into(),
        ));
    }
    if current != "confirmed" {
        sqlx::query("UPDATE orders SET status=$2,updated_at=NOW() WHERE id=$1")
            .bind(order_id)
            .bind("confirmed")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata) VALUES($1,'order_review','order',$2,$3)").bind(auth_user.user_id).bind(order_id.to_string()).bind(json!({"from":current,"to":"confirmed"})).execute(&mut *tx).await?;
        crate::services::native_automation::enqueue_order_decision(&mut tx, order_id, "confirmed")
            .await?;
        // Reflect the real, authorized owner decision in any open review tasks.
        sqlx::query(
            "UPDATE native_automation_tasks
             SET status='RESOLVED',resolved_by=$2,resolved_at=NOW(),updated_at=NOW()
             WHERE order_id=$1 AND status='OPEN'",
        )
        .bind(order_id)
        .bind(auth_user.user_id)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;

    Ok(Json(
        json!({ "success": true, "message": "Order approved" }),
    ))
}

pub async fn reject_order(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path(order_id): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    check_role(&auth_user, &["owner", "plant_owner", "admin"])?;

    super::loads_routes::ensure_order_access(&state, &auth_user, order_id, false).await?;
    super::staff_module_permissions::require_order(
        &state,
        &auth_user,
        order_id,
        "dispatch_queue",
        super::staff_module_permissions::Action::Edit,
    )
    .await?;
    let mut tx = state.db.begin().await?;
    let (current, customer_id, order_number): (String, Uuid, String) =
        sqlx::query_as("SELECT status,customer_id,order_number FROM orders WHERE id=$1 FOR UPDATE")
            .bind(order_id)
            .fetch_one(&mut *tx)
            .await?;
    if current != "rejected" && current != "pending" {
        return Err(AppError::Conflict(
            "Only a pending order can be reviewed".into(),
        ));
    }
    if current != "rejected" {
        // An already accepted offer cannot be revoked through ordinary rejection.
        // In-flight money requires controlled reconciliation before cancellation.
        let customer_accepted: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM order_payment_offers WHERE order_id=$1 AND customer_accepted_at IS NOT NULL)"
        ).bind(order_id).fetch_one(&mut *tx).await?;
        if customer_accepted {
            return Err(AppError::Conflict(
                "Customer accepted commercial terms; use controlled cancellation and financial review".into()
            ));
        }
        sqlx::query("UPDATE orders SET status=$2,updated_at=NOW() WHERE id=$1")
            .bind(order_id)
            .bind("rejected")
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE order_payment_offers SET status='CANCELLED',updated_at=NOW() WHERE order_id=$1 AND status='OFFERED'")
            .bind(order_id).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata) VALUES($1,'order_review','order',$2,$3)").bind(auth_user.user_id).bind(order_id.to_string()).bind(json!({"from":current,"to":"rejected"})).execute(&mut *tx).await?;
        sqlx::query(
            "INSERT INTO notifications(user_id,title,body,notification_type,reference_id) \
             VALUES($1,$2,$3,'order_rejected',$4)"
        ).bind(customer_id)
         .bind(format!("Order {order_number} was declined"))
         .bind("The plant declined this order request. No payment was collected by the new order request flow.")
         .bind(order_id.to_string())
         .execute(&mut *tx).await?;
        crate::services::native_automation::enqueue_order_decision(&mut tx, order_id, "rejected")
            .await?;
        sqlx::query(
            "UPDATE native_automation_tasks
             SET status='RESOLVED',resolved_by=$2,resolved_at=NOW(),updated_at=NOW()
             WHERE order_id=$1 AND status='OPEN'",
        )
        .bind(order_id)
        .bind(auth_user.user_id)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;

    Ok(Json(
        json!({ "success": true, "message": "Order rejected" }),
    ))
}

pub async fn list_owner_fleet(
    State(state): State<AppState>,
    auth_user: AuthUser,
) -> Result<impl IntoResponse, AppError> {
    check_role(&auth_user, &["owner", "plant_owner", "admin"])?;

    let plants = admin_permitted_plants(&state, &auth_user, "fleet_availability").await?;
    let rows = sqlx::query(
        r#"
        SELECT m.id, m.registration_number, m.capacity_m3, m.status,
               m.last_latitude, m.last_longitude, m.last_ping_at,
               p.name as plant_name, u.full_name as driver_name
        FROM transit_mixers m
        INNER JOIN rmc_plants p ON p.id = m.plant_id
        LEFT JOIN users u ON u.id = m.driver_id
        WHERE p.id = ANY($1)
        ORDER BY p.name, m.registration_number
        "#,
    )
    .bind(&plants)
    .fetch_all(&state.db)
    .await?;

    let fleet: Vec<_> = rows
        .into_iter()
        .map(|r| {
            let id: Uuid = r.get("id");
            let reg: String = r.get("registration_number");
            let cap: bigdecimal::BigDecimal = r.get("capacity_m3");
            let st: String = r.get("status");
            let plant_name: String = r.get("plant_name");
            let driver_name: Option<String> = r.get("driver_name");
            let lat: Option<f64> = r.get("last_latitude");
            let lon: Option<f64> = r.get("last_longitude");
            let ping: Option<chrono::DateTime<chrono::Utc>> = r.get("last_ping_at");

            json!({
                "id": id,
                "registration_number": reg,
                "capacity_m3": cap,
                "status": st,
                "plant_name": plant_name,
                "driver_name": driver_name,
                "last_latitude": lat,
                "last_longitude": lon,
                "last_ping_at": ping
            })
        })
        .collect();

    Ok(Json(json!({ "success": true, "fleet": fleet })))
}

pub async fn list_owner_drivers(
    State(state): State<AppState>,
    auth_user: AuthUser,
) -> Result<impl IntoResponse, AppError> {
    check_role(&auth_user, &["owner", "plant_owner", "admin"])?;

    let plants = admin_permitted_plants(&state, &auth_user, "driver_roster").await?;
    let rows = sqlx::query(
        r#"
        SELECT u.id, u.full_name, u.phone, u.email,
               p.name as plant_name, m.registration_number as vehicle
        FROM plant_staff ps
        INNER JOIN rmc_plants p ON p.id = ps.plant_id
        INNER JOIN users u ON u.id = ps.user_id
        LEFT JOIN transit_mixers m ON m.driver_id = u.id AND m.plant_id = p.id
        WHERE p.id = ANY($1) AND (ps.role = 'driver' OR u.role = 'driver') AND ps.is_active = TRUE AND ps.removed_at IS NULL
        ORDER BY p.name, u.full_name
        "#,
    )
    .bind(&plants)
    .fetch_all(&state.db)
    .await?;

    let drivers: Vec<_> = rows
        .into_iter()
        .map(|r| {
            let id: Uuid = r.get("id");
            let name: String = r.get("full_name");
            let phone: Option<String> = r.get("phone");
            let email: Option<String> = r.get("email");
            let plant_name: String = r.get("plant_name");
            let vehicle: Option<String> = r.get("vehicle");

            json!({
                "id": id,
                "name": name,
                "phone": phone,
                "email": email,
                "plant_name": plant_name,
                "assigned_vehicle": vehicle
            })
        })
        .collect();

    Ok(Json(json!({ "success": true, "drivers": drivers })))
}

pub async fn list_owner_incidents(
    State(state): State<AppState>,
    auth_user: AuthUser,
) -> Result<impl IntoResponse, AppError> {
    check_role(&auth_user, &["owner", "plant_owner", "admin"])?;

    let mut plants: Vec<_> = assigned_plants(&state, &auth_user)
        .await?
        .into_iter()
        .map(|(id, _, _)| id)
        .collect();
    if auth_user.role == "admin" {
        let allowed = match plants.as_slice() {
            [plant] => {
                super::staff_module_permissions::viewable_modules(&state, &auth_user, *plant)
                    .await?
                    .contains("incidents")
            }
            _ => false,
        };
        if !allowed {
            plants.clear();
        }
    }

    let rows = sqlx::query(
        r#"
        SELECT s.id, s.alert_type, s.message, s.status, s.latitude, s.longitude, s.created_at, s.resolved_at,
               u.full_name as driver_name, u.phone as driver_phone
        FROM driver_sos_alerts s
        INNER JOIN users u ON u.id = s.driver_id
        INNER JOIN driver_sos_plant_scope scope ON scope.id = s.id
        WHERE scope.plant_id = ANY($1)
        ORDER BY s.created_at DESC
        LIMIT 50
        "#,
    )
    .bind(&plants)
    .fetch_all(&state.db)
    .await?;

    let incidents: Vec<_> = rows
        .into_iter()
        .map(|r| {
            let id: Uuid = r.get("id");
            let alert_type: String = r.get("alert_type");
            let message: Option<String> = r.get("message");
            let status: String = r.get("status");
            let lat: Option<f64> = r.get("latitude");
            let lon: Option<f64> = r.get("longitude");
            let created_at: chrono::DateTime<chrono::Utc> = r.get("created_at");
            let resolved_at: Option<chrono::DateTime<chrono::Utc>> = r.get("resolved_at");
            let driver_name: String = r.get("driver_name");
            let driver_phone: Option<String> = r.get("driver_phone");

            json!({
                "id": id,
                "alert_type": alert_type,
                "message": message,
                "status": status,
                "latitude": lat,
                "longitude": lon,
                "driver_name": driver_name,
                "driver_phone": driver_phone,
                "created_at": created_at,
                "resolved_at": resolved_at
            })
        })
        .collect();

    Ok(Json(json!({ "success": true, "incidents": incidents })))
}

pub async fn resolve_incident(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path(incident_id): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    check_role(&auth_user, &["owner", "plant_owner", "admin"])?;

    let not_found = || AppError::NotFound("Incident not found in your plants".into());
    let plant: Uuid = sqlx::query_scalar("SELECT plant_id FROM driver_sos_plant_scope WHERE id=$1")
        .bind(incident_id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(not_found)?;
    super::staff_module_permissions::require(
        &state,
        &auth_user,
        plant,
        "incidents",
        super::staff_module_permissions::Action::Edit,
    )
    .await
    .map_err(|error| match error {
        AppError::Forbidden(_) => not_found(),
        other => other,
    })?;

    let updated = sqlx::query(
        "UPDATE driver_sos_alerts s
         SET status='RESOLVED', resolved_by=$1, resolved_at=COALESCE(s.resolved_at,NOW())
         FROM driver_sos_plant_scope scope
         WHERE s.id=$2 AND scope.id=s.id AND scope.plant_id=$3",
    )
    .bind(auth_user.user_id)
    .bind(incident_id)
    .bind(plant)
    .execute(&state.db)
    .await?;
    if updated.rows_affected() != 1 {
        return Err(not_found());
    }

    Ok(Json(
        json!({ "success": true, "message": "Incident resolved" }),
    ))
}

pub async fn list_owner_invoices(
    State(state): State<AppState>,
    auth_user: AuthUser,
) -> Result<impl IntoResponse, AppError> {
    owner_invoices(state, auth_user, None).await
}

pub async fn list_owner_plant_invoices(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path(plant_id): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    owner_invoices(state, auth_user, Some(plant_id)).await
}

async fn owner_invoices(
    state: AppState,
    auth_user: AuthUser,
    plant_id: Option<Uuid>,
) -> Result<Json<serde_json::Value>, AppError> {
    check_role(&auth_user, &["owner", "plant_owner", "admin"])?;

    let plants = admin_permitted_plants(&state, &auth_user, "billing_ledger").await?;
    let invoices:Vec<serde_json::Value>=sqlx::query_scalar("SELECT jsonb_build_object('id',i.id,'invoice_number',i.invoice_number,'invoice_date',i.invoice_date,'order_number',o.order_number,'customer_name',u.full_name,'grade',o.concrete_grade,'quantity',o.total_quantity_m3::DOUBLE PRECISION,'subtotal_amount',i.subtotal_amount::DOUBLE PRECISION,'tax_amount',i.tax_amount::DOUBLE PRECISION,'total_amount',i.total_amount::DOUBLE PRECISION,'total',i.total_amount::DOUBLE PRECISION,'paid',COALESCE(pay.paid,0)::DOUBLE PRECISION,'balance',(i.total_amount-COALESCE(pay.paid,0))::DOUBLE PRECISION,'status',i.status,'has_print_document',d.invoice_id IS NOT NULL,'plant_name',p.name) FROM plant_invoices i JOIN rmc_plants p ON p.id=i.plant_id LEFT JOIN invoice_documents d ON d.invoice_id=i.id LEFT JOIN orders o ON o.id=i.order_id LEFT JOIN users u ON u.id=i.customer_id LEFT JOIN LATERAL(SELECT SUM(amount) paid FROM plant_payments WHERE invoice_id=i.id) pay ON TRUE WHERE p.id=ANY($1) AND ($2::uuid IS NULL OR i.plant_id=$2) ORDER BY i.created_at DESC")
 .bind(&plants).bind(plant_id).fetch_all(&state.db).await?;
    let billed: f64 = invoices
        .iter()
        .map(|v| v["total"].as_f64().unwrap_or(0.0))
        .sum();
    let received: f64 = invoices
        .iter()
        .map(|v| v["paid"].as_f64().unwrap_or(0.0))
        .sum();
    Ok(Json(
        json!({"success":true,"invoices":invoices,"summary":{"billed":billed,"received":received,"outstanding":billed-received}}),
    ))
}

#[derive(Debug, Deserialize, Serialize)]
pub struct OwnerPaymentPayload {
    pub invoice_id: Option<Uuid>,
    pub amount: f64,
    pub payment_method: Option<String>,
    pub transaction_ref: Option<String>,
    pub request_id: Option<String>,
}

pub async fn record_owner_invoice_payment(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path(invoice_id): Path<Uuid>,
    Json(payload): Json<OwnerPaymentPayload>,
) -> Result<impl IntoResponse, AppError> {
    record_owner_payment_internal(&state, &auth_user, invoice_id, payload).await
}

pub async fn record_owner_payment(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Json(payload): Json<OwnerPaymentPayload>,
) -> Result<impl IntoResponse, AppError> {
    let invoice_id = payload
        .invoice_id
        .ok_or_else(|| AppError::BadRequest("invoice_id is required".to_string()))?;
    record_owner_payment_internal(&state, &auth_user, invoice_id, payload).await
}

async fn record_owner_payment_internal(
    state: &AppState,
    auth_user: &AuthUser,
    invoice_id: Uuid,
    payload: OwnerPaymentPayload,
) -> Result<axum::response::Response, AppError> {
    let result = crate::services::billing_service::payment(
        state,
        auth_user,
        invoice_id,
        crate::services::billing_service::PaymentInput {
            amount: payload.amount,
            payment_method: payload.payment_method,
            transaction_ref: payload.transaction_ref,
            notes: None,
            request_id: payload.request_id,
        },
    )
    .await?;
    Ok(Json(result).into_response())
}

pub async fn get_owner_ledger(
    State(state): State<AppState>,
    auth_user: AuthUser,
) -> Result<impl IntoResponse, AppError> {
    check_role(&auth_user, &["owner", "plant_owner", "admin"])?;

    let plants = admin_permitted_plants(&state, &auth_user, "billing_ledger").await?;
    let payments = sqlx::query(
        r#"
        SELECT p.id, p.amount, p.payment_method, p.transaction_ref, p.payment_date,
               pl.name as plant_name, i.invoice_number
        FROM plant_payments p
        INNER JOIN rmc_plants pl ON pl.id = p.plant_id
        LEFT JOIN plant_invoices i ON i.id = p.invoice_id
        WHERE pl.id = ANY($1)
        ORDER BY p.payment_date DESC, p.created_at DESC
        LIMIT 50
        "#,
    )
    .bind(&plants)
    .fetch_all(&state.db)
    .await?;

    let expenses = sqlx::query(
        r#"
        SELECT e.id, e.category, e.amount, e.expense_date, e.vendor, e.payment_method,
               pl.name as plant_name
        FROM plant_expenses e
        INNER JOIN rmc_plants pl ON pl.id = e.plant_id
        WHERE pl.id = ANY($1)
        ORDER BY e.expense_date DESC, e.created_at DESC
        LIMIT 50
        "#,
    )
    .bind(&plants)
    .fetch_all(&state.db)
    .await?;

    Ok(Json(json!({
        "success": true,
        "credits": payments.into_iter().map(|p| {
            let id: Uuid = p.get("id");
            let amount: bigdecimal::BigDecimal = p.get("amount");
            let method: String = p.get("payment_method");
            let reference: Option<String> = p.get("transaction_ref");
            let date: chrono::NaiveDate = p.get("payment_date");
            let plant_name: String = p.get("plant_name");
            let invoice_number: Option<String> = p.get("invoice_number");
            json!({
                "id": id,
                "amount": amount,
                "method": method,
                "reference": reference,
                "date": date,
                "plant_name": plant_name,
                "invoice_number": invoice_number
            })
        }).collect::<Vec<_>>(),
        "debits": expenses.into_iter().map(|e| {
            let id: Uuid = e.get("id");
            let category: String = e.get("category");
            let amount: bigdecimal::BigDecimal = e.get("amount");
            let date: chrono::NaiveDate = e.get("expense_date");
            let vendor: Option<String> = e.get("vendor");
            let method: Option<String> = e.get("payment_method");
            let plant_name: String = e.get("plant_name");
            json!({
                "id": id,
                "category": category,
                "amount": amount,
                "date": date,
                "vendor": vendor,
                "method": method,
                "plant_name": plant_name
            })
        }).collect::<Vec<_>>()
    })))
}

pub async fn get_owner_insights(
    State(state): State<AppState>,
    auth_user: AuthUser,
) -> Result<impl IntoResponse, AppError> {
    check_role(&auth_user, &["owner", "plant_owner", "admin"])?;
    let ids = visible_plant_ids(&state, &auth_user).await?;
    let days:Vec<(chrono::NaiveDate,f64,f64,f64)>=sqlx::query_as(r#"
        WITH reporting_days AS (
            SELECT (NOW() AT TIME ZONE 'Asia/Kolkata')::date - days_ago AS day
            FROM generate_series(0,6) AS offsets(days_ago)
        )
        SELECT day,
            (SELECT coalesce(sum(total_quantity_m3),0)::double precision FROM orders WHERE plant_id=ANY($1) AND delivery_date=day AND lower(status) NOT IN('draft','cancelled','rejected')),
            (SELECT coalesce(sum(d.delivered_quantity),0)::double precision
             FROM proof_of_deliveries d JOIN order_loads l ON l.id=d.load_id JOIN orders o ON o.id=l.order_id
             WHERE o.plant_id=ANY($1)
               AND d.delivered_at >= (day::timestamp AT TIME ZONE 'Asia/Kolkata')
               AND d.delivered_at < ((day+1)::timestamp AT TIME ZONE 'Asia/Kolkata')),
            (SELECT coalesce(sum(amount),0)::double precision FROM plant_payments WHERE plant_id=ANY($1) AND invoice_id IS NOT NULL AND payment_date=day)
        FROM reporting_days ORDER BY day
    "#).bind(&ids).fetch_all(&state.db).await?;
    let labels: Vec<String> = days.iter().map(|d| d.0.format("%a").to_string()).collect();
    let ordered: Vec<f64> = days.iter().map(|d| d.1).collect();
    let delivered: Vec<f64> = days.iter().map(|d| d.2).collect();
    let payments: Vec<f64> = days.iter().map(|d| d.3).collect();
    Ok(Json(
        json!({"labels":labels,"dates":days.iter().map(|d|d.0).collect::<Vec<_>>(),"ordered":ordered,"delivered":delivered,"payments":payments,"totals":{"ordered":ordered.iter().sum::<f64>(),"delivered":delivered.iter().sum::<f64>(),"payments":payments.iter().sum::<f64>()},"quantity_source":"RECORDED_POD","payment_source":"RECORDED_INVOICE_PAYMENTS"}),
    ))
}

pub async fn create_order_invoice(
    State(state): State<AppState>,
    user: AuthUser,
    Path(order): Path<Uuid>,
) -> Result<Json<serde_json::Value>, AppError> {
    Ok(Json(
        crate::services::billing_service::create_invoice(&state, &user, order).await?,
    ))
}
