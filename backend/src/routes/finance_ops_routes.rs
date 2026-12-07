use crate::{
    auth::{middleware::check_role, AuthUser},
    error::AppError,
    state::AppState,
};
use axum::{
    extract::{Path, State},
    response::IntoResponse,
    Json,
};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::Row;
use uuid::Uuid;

async fn ensure_plant_staff_or_owner(
    state: &AppState,
    auth_user: &AuthUser,
    plant_id: Uuid,
) -> Result<(), AppError> {
    super::business_routes::ensure_plant_staff_or_owner(state, auth_user, plant_id).await
}

#[derive(Debug, Deserialize, Serialize)]
pub struct CreateQuotationPayload {
    pub customer_id: Option<Uuid>,
    pub request_id: Option<Uuid>,
    pub customer_name: String,
    pub customer_mobile: Option<String>,
    pub site_name: String,
    pub site_address: String,
    pub grade: String,
    pub quantity_m3: f64,
    pub rate_per_m3: f64,
    pub gst_rate: Option<f64>,
    pub transport_amount: Option<f64>,
    pub pumping_amount: Option<f64>,
    pub valid_until: String,
    pub notes: Option<String>,
}

pub async fn list_plant_quotations(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path(plant_id): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    check_role(&auth_user, &["owner", "plant_owner", "admin", "accountant"])?;
    ensure_plant_staff_or_owner(&state, &auth_user, plant_id).await?;
    super::staff_module_permissions::require(
        &state,
        &auth_user,
        plant_id,
        "quotations",
        super::staff_module_permissions::Action::View,
    )
    .await?;
    let rows:Vec<serde_json::Value>=sqlx::query_scalar("SELECT to_jsonb(q)||jsonb_build_object('quantity_m3',q.quantity_m3::DOUBLE PRECISION,'rate_per_m3',q.rate_per_m3::DOUBLE PRECISION,'gst_rate',q.gst_rate::DOUBLE PRECISION,'transport_amount',q.transport_amount::DOUBLE PRECISION,'pumping_amount',q.pumping_amount::DOUBLE PRECISION,'total',q.total_amount::DOUBLE PRECISION,'total_amount',q.total_amount::DOUBLE PRECISION,'customer_response_reason',q.decline_reason,'order_number',o.order_number) FROM plant_quotations q LEFT JOIN orders o ON o.quotation_id=q.id WHERE q.plant_id=$1 ORDER BY q.created_at DESC LIMIT 500")
        .bind(plant_id).fetch_all(&state.db).await?;
    Ok(Json(json!({"success":true,"quotations":rows})))
}

pub async fn create_plant_quotation(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path(plant_id): Path<Uuid>,
    Json(payload): Json<CreateQuotationPayload>,
) -> Result<impl IntoResponse, AppError> {
    check_role(&auth_user, &["owner", "plant_owner", "admin", "accountant"])?;
    ensure_plant_staff_or_owner(&state, &auth_user, plant_id).await?;
    super::staff_module_permissions::require(
        &state,
        &auth_user,
        plant_id,
        "quotations",
        super::staff_module_permissions::Action::Create,
    )
    .await?;
    Ok(Json(
        crate::services::commercial_service::issue(&state, auth_user.user_id, plant_id, payload)
            .await?,
    ))
}

pub async fn list_plant_quotation_requests(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path(plant_id): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    check_role(&auth_user, &["owner", "plant_owner", "admin", "accountant"])?;
    ensure_plant_staff_or_owner(&state, &auth_user, plant_id).await?;
    super::staff_module_permissions::require(
        &state,
        &auth_user,
        plant_id,
        "quotations",
        super::staff_module_permissions::Action::View,
    )
    .await?;
    let rows:Vec<serde_json::Value>=sqlx::query_scalar("SELECT to_jsonb(r)-'response_payload'||jsonb_build_object('customer_name',coalesce(l.customer_name,u.full_name),'customer_mobile',u.phone,'customer_email',l.customer_email,'customer_gstin',l.customer_gstin,'site_contact_phone',l.site_contact_phone,'delivery_date',r.required_date,'site_lat',l.site_lat,'site_lng',l.site_lng,'site_name',s.name,'site_address',s.address_line,'quantity',r.quantity_m3::DOUBLE PRECISION,'quantity_m3',r.quantity_m3::DOUBLE PRECISION,'status',CASE r.status WHEN 'PENDING' THEN 'REQUESTED' ELSE r.status END,'quotation_number',q.quotation_number,'quoted_total',q.total_amount::DOUBLE PRECISION) FROM customer_quotation_requests r JOIN users u ON u.id=r.customer_id LEFT JOIN customer_sites s ON s.id=r.site_id AND s.customer_id=r.customer_id LEFT JOIN rmc_rfq_leads l ON l.canonical_request_id=r.id LEFT JOIN LATERAL(SELECT quotation_number,total_amount FROM plant_quotations WHERE request_id=r.id ORDER BY created_at LIMIT 1) q ON TRUE WHERE r.plant_id=$1 ORDER BY r.created_at DESC LIMIT 500")
        .bind(plant_id).fetch_all(&state.db).await?;
    Ok(Json(json!({"success":true,"requests":rows})))
}

#[derive(Debug, Deserialize, Serialize)]
pub struct RespondRfqPayload {
    pub action: String,
    pub rate_per_m3: Option<f64>,
    pub gst_rate: Option<f64>,
    pub transport_amount: Option<f64>,
    pub pumping_amount: Option<f64>,
    pub valid_until: Option<String>,
    pub decline_reason: Option<String>,
    pub notes: Option<String>,
}

pub async fn respond_quotation_request(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path((plant_id, request_id)): Path<(Uuid, Uuid)>,
    Json(payload): Json<RespondRfqPayload>,
) -> Result<impl IntoResponse, AppError> {
    check_role(&auth_user, &["owner", "plant_owner", "admin", "accountant"])?;
    ensure_plant_staff_or_owner(&state, &auth_user, plant_id).await?;
    super::staff_module_permissions::require(
        &state,
        &auth_user,
        plant_id,
        "quotations",
        match payload.action.as_str() {
            "SEND" => super::staff_module_permissions::Action::Create,
            "DECLINE" => super::staff_module_permissions::Action::Edit,
            _ => {
                return Err(AppError::BadRequest(
                    "Action must be SEND or DECLINE".into(),
                ))
            }
        },
    )
    .await?;
    Ok(Json(
        crate::services::commercial_service::respond(
            &state,
            auth_user.user_id,
            plant_id,
            request_id,
            payload,
        )
        .await?,
    ))
}

pub async fn list_customer_quotations(
    State(state): State<AppState>,
    auth_user: AuthUser,
) -> Result<impl IntoResponse, AppError> {
    check_role(&auth_user, &["customer"])?;
    let quotes:Vec<serde_json::Value>=sqlx::query_scalar("SELECT to_jsonb(q)||jsonb_build_object('plant_name',p.name,'plant_phone',p.contact_phone,'site_id',r.site_id,'quantity_m3',q.quantity_m3::DOUBLE PRECISION,'rate_per_m3',q.rate_per_m3::DOUBLE PRECISION,'gst_rate',q.gst_rate::DOUBLE PRECISION,'transport_amount',q.transport_amount::DOUBLE PRECISION,'pumping_amount',q.pumping_amount::DOUBLE PRECISION,'total',q.total_amount::DOUBLE PRECISION,'total_amount',q.total_amount::DOUBLE PRECISION,'gst_amount',ROUND((q.quantity_m3*q.rate_per_m3+q.transport_amount+q.pumping_amount)*q.gst_rate/100,2)::DOUBLE PRECISION,'order_id',o.id,'order_number',o.order_number) FROM plant_quotations q JOIN rmc_plants p ON p.id=q.plant_id LEFT JOIN customer_quotation_requests r ON r.id=q.request_id AND r.customer_id=q.customer_id LEFT JOIN orders o ON o.quotation_id=q.id WHERE q.customer_id=$1 ORDER BY q.created_at DESC LIMIT 500")
        .bind(auth_user.user_id).fetch_all(&state.db).await?;
    Ok(Json(json!({"success":true,"quotations":quotes})))
}

#[derive(Debug, Deserialize, Serialize)]
pub struct CustomerQuotationDecisionPayload {
    pub action: String,
    pub reason: Option<String>,
}

pub async fn decide_customer_quotation(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path(quotation_id): Path<Uuid>,
    Json(payload): Json<CustomerQuotationDecisionPayload>,
) -> Result<impl IntoResponse, AppError> {
    check_role(&auth_user, &["customer"])?;
    let new_status = match payload.action.as_str() {
        "ACCEPT" => "ACCEPTED",
        "DECLINE" => "DECLINED",
        _ => {
            return Err(AppError::BadRequest(
                "Action must be ACCEPT or DECLINE".into(),
            ))
        }
    };
    if payload.reason.as_ref().is_some_and(|s| s.len() > 2000) {
        return Err(AppError::BadRequest("Reason is too long".into()));
    }
    let mut tx = state.db.begin().await?;
    let row = sqlx::query(
        "SELECT status,valid_until FROM plant_quotations WHERE id=$1 AND customer_id=$2 FOR UPDATE",
    )
    .bind(quotation_id)
    .bind(auth_user.user_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::NotFound("Quotation not found".into()))?;
    let status: String = row.get("status");
    if status != new_status {
        if status != "SENT"
            || row.get::<chrono::NaiveDate, _>("valid_until") < chrono::Utc::now().date_naive()
        {
            return Err(AppError::Conflict(
                "Only an unexpired sent quotation can be decided".into(),
            ));
        }
        sqlx::query(
            "UPDATE plant_quotations SET status=$1,decline_reason=$2,updated_at=NOW() WHERE id=$3",
        )
        .bind(new_status)
        .bind(payload.reason)
        .bind(quotation_id)
        .execute(&mut *tx)
        .await?;
        sqlx::query("INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata) VALUES($1,'quotation.decision','quotation',$2,$3)").bind(auth_user.user_id).bind(quotation_id.to_string()).bind(json!({"from":status,"to":new_status})).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(Json(json!({"success":true,"status":new_status})))
}

#[derive(Debug, Deserialize, Serialize)]
pub struct ExpensePayload {
    pub category: String,
    pub amount: f64,
    pub expense_date: Option<String>,
    pub vendor: Option<String>,
    pub reference: Option<String>,
    pub payment_method: Option<String>,
    pub notes: Option<String>,
}

pub async fn list_plant_expenses(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path(plant_id): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    ensure_plant_staff_or_owner(&state, &auth_user, plant_id).await?;
    super::staff_module_permissions::require(
        &state,
        &auth_user,
        plant_id,
        "expenses",
        super::staff_module_permissions::Action::View,
    )
    .await?;
    check_role(&auth_user, &["owner", "plant_owner", "admin", "accountant"])?;

    let rows = sqlx::query(
        r#"
        SELECT id, category, amount, expense_date, vendor, reference, payment_method, notes, created_at
        FROM plant_expenses WHERE plant_id = $1 ORDER BY expense_date DESC, created_at DESC
        "#,
    )
    .bind(plant_id)
    .fetch_all(&state.db)
    .await?;

    let expenses: Vec<_> = rows
        .into_iter()
        .map(|r| {
            let id: Uuid = r.get("id");
            let category: String = r.get("category");
            let amount: bigdecimal::BigDecimal = r.get("amount");
            let expense_date: chrono::NaiveDate = r.get("expense_date");
            let vendor: Option<String> = r.get("vendor");
            let reference: Option<String> = r.get("reference");
            let payment_method: String = r.get("payment_method");
            let notes: Option<String> = r.get("notes");
            let created_at: chrono::DateTime<chrono::Utc> = r.get("created_at");

            json!({
                "id": id,
                "category": category,
                "amount": amount,
                "expense_date": expense_date,
                "vendor": vendor,
                "reference": reference,
                "payment_method": payment_method,
                "notes": notes,
                "created_at": created_at
            })
        })
        .collect();

    Ok(Json(json!({ "success": true, "expenses": expenses })))
}

fn parse_optional_date(raw: Option<String>, field: &str) -> Result<NaiveDate, AppError> {
    match raw {
        Some(s) => NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d")
            .map_err(|_| AppError::BadRequest(format!("Invalid {field}; use YYYY-MM-DD"))),
        None => Ok(chrono::Utc::now().naive_utc().date()),
    }
}

const MAX_FINANCE_AMOUNT: f64 = 99_999_999.99;

fn validate_finance_number(value: f64, positive: bool, field: &str) -> Result<f64, AppError> {
    let valid = value.is_finite()
        && if positive { value > 0.0 } else { value >= 0.0 }
        && value <= MAX_FINANCE_AMOUNT;
    if !valid {
        return Err(AppError::BadRequest(format!(
            "{field} must be a valid {} amount",
            if positive { "positive" } else { "non-negative" }
        )));
    }
    let paise = value * 100.0;
    if (paise - paise.round()).abs() > 1e-5 {
        return Err(AppError::BadRequest(format!(
            "{field} may use at most two decimal places"
        )));
    }
    Ok(value)
}

pub async fn record_plant_expense(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path(plant_id): Path<Uuid>,
    Json(payload): Json<ExpensePayload>,
) -> Result<impl IntoResponse, AppError> {
    check_role(&auth_user, &["owner", "plant_owner", "admin", "accountant"])?;
    ensure_plant_staff_or_owner(&state, &auth_user, plant_id).await?;
    super::staff_module_permissions::require(
        &state,
        &auth_user,
        plant_id,
        "expenses",
        super::staff_module_permissions::Action::Create,
    )
    .await?;

    let category = payload.category.trim();
    if category.is_empty() {
        return Err(AppError::BadRequest("Expense category is required".into()));
    }
    let amount = validate_finance_number(payload.amount, true, "Expense amount")?;
    let dt = parse_optional_date(payload.expense_date, "expense date")?;

    let mut tx = state.db.begin().await?;
    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO plant_expenses (
            plant_id, recorded_by, category, amount, expense_date, vendor, reference, payment_method, notes
        )
        VALUES ($1, $2, $3, $4::numeric, $5, $6, $7, $8, $9)
        RETURNING id
        "#,
    )
    .bind(plant_id)
    .bind(auth_user.user_id)
    .bind(category)
    .bind(amount)
    .bind(dt)
    .bind(&payload.vendor)
    .bind(&payload.reference)
    .bind(payload.payment_method.unwrap_or_else(|| "cash".to_string()))
    .bind(&payload.notes)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata) VALUES($1,'plant_expense.record','plant_expense',$2,$3)",
    )
    .bind(auth_user.user_id)
    .bind(id.to_string())
    .bind(json!({"plant_id": plant_id, "category": category, "amount": amount, "actor_role": auth_user.role}))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    Ok(Json(
        json!({ "success": true, "id": id, "message": "Expense recorded" }),
    ))
}

#[derive(Debug, Deserialize, Serialize)]
pub struct DieselPayload {
    pub transaction_type: String,
    pub litres: f64,
    pub rate_per_litre: Option<f64>,
    pub vehicle_id: Option<Uuid>,
    pub supplier_id: Option<Uuid>,
    pub odometer_km: Option<f64>,
    pub reference: Option<String>,
    pub notes: Option<String>,
}

pub async fn list_diesel_transactions(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path(plant_id): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    ensure_plant_staff_or_owner(&state, &auth_user, plant_id).await?;
    super::staff_module_permissions::require(
        &state,
        &auth_user,
        plant_id,
        "diesel_ledger",
        super::staff_module_permissions::Action::View,
    )
    .await?;

    let rows = sqlx::query(
        r#"
        SELECT d.id, d.transaction_type, d.litres, d.rate_per_litre, d.odometer_km,
               d.reference, d.notes, d.transaction_date, d.created_at,
               m.registration_number as vehicle_number, s.name as supplier_name
        FROM diesel_transactions d
        LEFT JOIN transit_mixers m ON m.id = d.vehicle_id
        LEFT JOIN plant_suppliers s ON s.id = d.supplier_id
        WHERE d.plant_id = $1
        ORDER BY d.transaction_date DESC, d.created_at DESC
        "#,
    )
    .bind(plant_id)
    .fetch_all(&state.db)
    .await?;

    let transactions: Vec<_> = rows
        .into_iter()
        .map(|r| {
            let id: Uuid = r.get("id");
            let transaction_type: String = r.get("transaction_type");
            let litres: bigdecimal::BigDecimal = r.get("litres");
            let rate_per_litre: Option<bigdecimal::BigDecimal> = r.get("rate_per_litre");
            let odometer_km: Option<bigdecimal::BigDecimal> = r.get("odometer_km");
            let vehicle_number: Option<String> = r.get("vehicle_number");
            let supplier_name: Option<String> = r.get("supplier_name");
            let reference: Option<String> = r.get("reference");
            let notes: Option<String> = r.get("notes");
            let transaction_date: chrono::NaiveDate = r.get("transaction_date");
            let created_at: chrono::DateTime<chrono::Utc> = r.get("created_at");

            json!({
                "id": id,
                "transaction_type": transaction_type,
                "litres": litres,
                "rate_per_litre": rate_per_litre,
                "odometer_km": odometer_km,
                "vehicle_number": vehicle_number,
                "supplier_name": supplier_name,
                "reference": reference,
                "notes": notes,
                "transaction_date": transaction_date,
                "created_at": created_at
            })
        })
        .collect();

    Ok(Json(
        json!({ "success": true, "transactions": transactions }),
    ))
}

pub async fn record_diesel_transaction(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path(plant_id): Path<Uuid>,
    Json(payload): Json<DieselPayload>,
) -> Result<impl IntoResponse, AppError> {
    check_role(
        &auth_user,
        &[
            "owner",
            "plant_owner",
            "admin",
            "accountant",
            "fleet_manager",
        ],
    )?;
    ensure_plant_staff_or_owner(&state, &auth_user, plant_id).await?;
    super::staff_module_permissions::require(
        &state,
        &auth_user,
        plant_id,
        "diesel_ledger",
        super::staff_module_permissions::Action::Create,
    )
    .await?;

    let litres = validate_finance_number(payload.litres, true, "Diesel litres")?;
    let rate = validate_finance_number(
        payload.rate_per_litre.unwrap_or(0.0),
        false,
        "Rate per litre",
    )?;
    let odometer =
        validate_finance_number(payload.odometer_km.unwrap_or(0.0), false, "Odometer km")?;
    let tx_type = payload.transaction_type.trim();
    if tx_type.is_empty() {
        return Err(AppError::BadRequest(
            "Diesel transaction type is required".into(),
        ));
    }

    if let Some(vehicle_id) = payload.vehicle_id {
        let same_plant: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM transit_mixers WHERE id=$1 AND plant_id=$2)",
        )
        .bind(vehicle_id)
        .bind(plant_id)
        .fetch_one(&state.db)
        .await?;
        if !same_plant {
            return Err(AppError::Forbidden(
                "Selected vehicle does not belong to this plant".into(),
            ));
        }
    }
    if let Some(supplier_id) = payload.supplier_id {
        let same_plant: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM plant_suppliers WHERE id=$1 AND plant_id=$2)",
        )
        .bind(supplier_id)
        .bind(plant_id)
        .fetch_one(&state.db)
        .await?;
        if !same_plant {
            return Err(AppError::Forbidden(
                "Selected supplier does not belong to this plant".into(),
            ));
        }
    }

    let mut tx = state.db.begin().await?;
    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO diesel_transactions (
            plant_id, recorded_by, transaction_type, litres, rate_per_litre,
            vehicle_id, supplier_id, odometer_km, reference, notes
        )
        VALUES ($1, $2, $3, $4::numeric, $5::numeric, $6, $7, $8::numeric, $9, $10)
        RETURNING id
        "#,
    )
    .bind(plant_id)
    .bind(auth_user.user_id)
    .bind(tx_type)
    .bind(litres)
    .bind(rate)
    .bind(payload.vehicle_id)
    .bind(payload.supplier_id)
    .bind(odometer)
    .bind(&payload.reference)
    .bind(&payload.notes)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata) VALUES($1,'diesel.transaction.record','diesel_transaction',$2,$3)",
    )
    .bind(auth_user.user_id)
    .bind(id.to_string())
    .bind(json!({"plant_id": plant_id, "transaction_type": tx_type, "litres": litres, "actor_role": auth_user.role}))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    Ok(Json(
        json!({ "success": true, "id": id, "message": "Diesel transaction recorded" }),
    ))
}

#[derive(Debug, Deserialize, Serialize)]
pub struct PurchaseReceiptPayload {
    pub supplier_id: Uuid,
    pub receipt_number: String,
    pub receipt_date: Option<String>,
    pub lines: serde_json::Value,
    pub gst_amount: Option<f64>,
    pub freight_amount: Option<f64>,
    pub total_amount: f64,
    pub notes: Option<String>,
}

pub async fn list_purchase_receipts(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path(plant_id): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    ensure_plant_staff_or_owner(&state, &auth_user, plant_id).await?;
    super::staff_module_permissions::require(
        &state,
        &auth_user,
        plant_id,
        "purchases",
        super::staff_module_permissions::Action::View,
    )
    .await?;

    let rows = sqlx::query(
        r#"
        SELECT p.id, p.receipt_number, p.receipt_date, p.lines, p.gst_amount,
               p.freight_amount, p.total_amount, p.notes, p.created_at,
               s.name as supplier_name
        FROM purchase_receipts p
        INNER JOIN plant_suppliers s ON s.id = p.supplier_id
        WHERE p.plant_id = $1
        ORDER BY p.receipt_date DESC, p.created_at DESC
        "#,
    )
    .bind(plant_id)
    .fetch_all(&state.db)
    .await?;

    let purchases: Vec<_> = rows
        .into_iter()
        .map(|r| {
            let id: Uuid = r.get("id");
            let receipt_number: String = r.get("receipt_number");
            let supplier_name: String = r.get("supplier_name");
            let receipt_date: chrono::NaiveDate = r.get("receipt_date");
            let lines: serde_json::Value = r.get("lines");
            let gst_amount: bigdecimal::BigDecimal = r.get("gst_amount");
            let freight_amount: bigdecimal::BigDecimal = r.get("freight_amount");
            let total_amount: bigdecimal::BigDecimal = r.get("total_amount");
            let notes: Option<String> = r.get("notes");
            let created_at: chrono::DateTime<chrono::Utc> = r.get("created_at");

            json!({
                "id": id,
                "receipt_number": receipt_number,
                "supplier_name": supplier_name,
                "receipt_date": receipt_date,
                "lines": lines,
                "gst_amount": gst_amount,
                "freight_amount": freight_amount,
                "total_amount": total_amount,
                "notes": notes,
                "created_at": created_at
            })
        })
        .collect();

    Ok(Json(json!({ "success": true, "purchases": purchases })))
}

pub async fn record_purchase_receipt(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path(plant_id): Path<Uuid>,
    Json(payload): Json<PurchaseReceiptPayload>,
) -> Result<impl IntoResponse, AppError> {
    check_role(
        &auth_user,
        &[
            "owner",
            "plant_owner",
            "admin",
            "accountant",
            "store_manager",
        ],
    )?;
    ensure_plant_staff_or_owner(&state, &auth_user, plant_id).await?;
    super::staff_module_permissions::require(
        &state,
        &auth_user,
        plant_id,
        "purchases",
        super::staff_module_permissions::Action::Create,
    )
    .await?;

    let receipt_number = payload.receipt_number.trim();
    if receipt_number.is_empty() {
        return Err(AppError::BadRequest(
            "Purchase receipt number is required".into(),
        ));
    }
    let gst_amount =
        validate_finance_number(payload.gst_amount.unwrap_or(0.0), false, "GST amount")?;
    let freight_amount = validate_finance_number(
        payload.freight_amount.unwrap_or(0.0),
        false,
        "Freight amount",
    )?;
    // Existing clients may send an unrounded total calculated from fractional quantities.
    let receipt_total = payload.total_amount;
    let rounded_total = if (0.0..=MAX_FINANCE_AMOUNT).contains(&receipt_total) {
        (receipt_total * 100.0).round() / 100.0
    } else {
        receipt_total
    };
    let total_amount = validate_finance_number(rounded_total, false, "Total amount")?;
    let dt = parse_optional_date(payload.receipt_date, "receipt date")?;

    let mut tx = state.db.begin().await?;
    let supplier_in_plant: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM plant_suppliers WHERE id=$1 AND plant_id=$2 FOR SHARE)",
    )
    .bind(payload.supplier_id)
    .bind(plant_id)
    .fetch_one(&mut *tx)
    .await?;
    if !supplier_in_plant {
        return Err(AppError::Forbidden(
            "Selected supplier does not belong to this plant".into(),
        ));
    }
    let mut stock_increments: Vec<(Uuid, f64)> = Vec::new();
    if let Some(items) = payload.lines.as_array() {
        let material_ids = items
            .iter()
            .map(|item| {
                item.get("material_id")
                    .and_then(|value| value.as_str())
                    .map(Uuid::parse_str)
                    .transpose()
            })
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| AppError::BadRequest("Invalid material_id in receipt lines".into()))?;
        let lock_ids: Vec<_> = material_ids.iter().flatten().copied().collect();
        // Match the material lock order used by production batches.
        let locked_materials: Vec<(Uuid, String)> = sqlx::query_as(
            "SELECT id,unit FROM plant_materials WHERE plant_id=$1 AND id=ANY($2) ORDER BY id FOR UPDATE",
        )
        .bind(plant_id)
        .bind(&lock_ids)
        .fetch_all(&mut *tx)
        .await?;
        let material_units: std::collections::HashMap<_, _> =
            locked_materials.into_iter().collect();

        for (item, mat_id) in items.iter().zip(material_ids) {
            if let Some(mat_id) = mat_id {
                let Some(inv_unit) = material_units.get(&mat_id) else {
                    return Err(AppError::Forbidden(
                        "Receipt line material does not belong to this plant".into(),
                    ));
                };
                if let Some(qty) = item
                    .get("quantity")
                    .or_else(|| item.get("qty"))
                    .and_then(|v| v.as_f64())
                {
                    if !qty.is_finite() || qty <= 0.0 || qty > 1_000_000.0 {
                        return Err(AppError::BadRequest(
                            "Receipt line quantity must be positive and bounded".into(),
                        ));
                    }
                    let line_unit = item
                        .get("unit")
                        .and_then(|v| v.as_str())
                        .map(|u| u.trim().to_ascii_lowercase().replace(' ', ""))
                        .filter(|u| !u.is_empty());
                    let inv_norm = inv_unit.trim().to_ascii_lowercase().replace(' ', "");
                    let delta = match line_unit.as_deref() {
                        None => qty,
                        Some(u) if u == inv_norm => qty,
                        Some("mt" | "t" | "ton" | "tons" | "tonne" | "tonnes")
                            if matches!(
                                inv_norm.as_str(),
                                "kg" | "kgs" | "kilogram" | "kilograms"
                            ) =>
                        {
                            qty * 1000.0
                        }
                        Some("kg" | "kgs" | "kilogram" | "kilograms")
                            if matches!(
                                inv_norm.as_str(),
                                "mt" | "t" | "ton" | "tons" | "tonne" | "tonnes"
                            ) =>
                        {
                            qty / 1000.0
                        }
                        Some("kl" | "kilolitre" | "kilolitres" | "kiloliter" | "kiloliters")
                            if matches!(
                                inv_norm.as_str(),
                                "l" | "ltr" | "litre" | "litres" | "liter" | "liters"
                            ) =>
                        {
                            qty * 1000.0
                        }
                        Some("l" | "ltr" | "litre" | "litres" | "liter" | "liters")
                            if matches!(
                                inv_norm.as_str(),
                                "kl" | "kilolitre" | "kilolitres" | "kiloliter" | "kiloliters"
                            ) =>
                        {
                            qty / 1000.0
                        }
                        Some(_) => {
                            return Err(AppError::BadRequest(
                                "Receipt line unit is incompatible with material stock unit".into(),
                            ))
                        }
                    };
                    stock_increments.push((mat_id, (delta * 1_000_000.0).round() / 1_000_000.0));
                }
            }
        }
    }

    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO purchase_receipts (
            plant_id, supplier_id, receipt_number, receipt_date, lines,
            gst_amount, freight_amount, total_amount, notes
        )
        VALUES ($1, $2, $3, $4, $5, $6::numeric, $7::numeric, $8::numeric, $9)
        RETURNING id
        "#,
    )
    .bind(plant_id)
    .bind(payload.supplier_id)
    .bind(receipt_number)
    .bind(dt)
    .bind(&payload.lines)
    .bind(gst_amount)
    .bind(freight_amount)
    .bind(total_amount)
    .bind(&payload.notes)
    .fetch_one(&mut *tx)
    .await?;

    for (mat_id, delta) in &stock_increments {
        sqlx::query(
            "UPDATE plant_materials SET current_stock = current_stock + $1::numeric, updated_at = NOW() WHERE id = $2 AND plant_id = $3",
        )
        .bind(delta)
        .bind(mat_id)
        .bind(plant_id)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO plant_material_adjustments (material_id, adjusted_by, quantity_change, reason) VALUES ($1, $2, $3::numeric, $4)",
        )
        .bind(mat_id)
        .bind(auth_user.user_id)
        .bind(delta)
        .bind(format!("PURCHASE_RECEIPT:{id}"))
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query(
        "INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata) VALUES($1,'purchase.receipt.record','purchase_receipt',$2,$3)",
    )
    .bind(auth_user.user_id)
    .bind(id.to_string())
    .bind(json!({"plant_id": plant_id, "supplier_id": payload.supplier_id, "receipt_number": receipt_number, "total_amount": total_amount, "stock_lines": stock_increments.len(), "actor_role": auth_user.role}))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    Ok(Json(
        json!({ "success": true, "id": id, "message": "Purchase receipt recorded" }),
    ))
}
