//! Dual-control commercial refunds. No client controls the destination account.
//! A provider acknowledgement never establishes settlement.
use super::{
    cashfree_sandbox, flag, get, live_keys, order_matches, payment_ref, provider_exceptions,
    razorpay, refund_minor, require_cashfree, API, VERSION,
};
use crate::{auth::control_center::WebAdmin, error::AppError, state::AppState};
use axum::{
    extract::{Path, State},
    http::HeaderMap,
    response::IntoResponse,
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{Postgres, Row, Transaction};
use uuid::Uuid;

type Scope = (String, Uuid, Uuid);
type Tx<'a> = Transaction<'a, Postgres>;

struct Target {
    id: Uuid,
    registration: bool,
    gateway: String,
    payment: Option<String>,
    session: Option<String>,
    minor: i64,
    status: String,
}

async fn authorize(
    state: &AppState,
    admin: &WebAdmin,
    headers: &HeaderMap,
    mutate: bool,
) -> Result<(), AppError> {
    admin.require("plant.view")?;
    admin.require("payment.view")?;
    if mutate {
        admin.require("plant_owners.manage")?;
    }
    crate::routes::control_center_routes::require_recent_step_up(state, admin, headers).await
}

fn enabled(state: &AppState, gateway: &str) -> bool {
    state.config.environment.eq_ignore_ascii_case("production")
        && flag("COMMERCIAL_LIVE_REFUNDS_ENABLED")
        && flag("COMMERCIAL_LIVE_MERCHANT_APPROVED")
        && flag("COMMERCIAL_LIVE_RECONCILE_ENABLED")
        && if razorpay::is_order(gateway) {
            flag("RAZORPAY_LIVE_REFUNDS_ENABLED") && razorpay::keys().is_ok()
        } else {
            live_keys(state)
                .and_then(|keys| require_cashfree(&keys))
                .is_ok()
        }
}

fn reason(value: &str) -> Result<&str, AppError> {
    let value = value.trim();
    if !(10..=500).contains(&value.chars().count()) || value.chars().any(char::is_control) {
        return Err(AppError::BadRequest(
            "Enter a reason of 10–500 printable characters".into(),
        ));
    }
    Ok(value)
}

async fn target(tx: &mut Tx<'_>, scope: &Scope) -> Result<Target, AppError> {
    let (kind, scope_id, order_id) = scope;
    let registration = kind == "registration";
    let row = if registration {
        // Registration scope is its contact lead; no placeholder plant needed.
        sqlx::query("SELECT id,gateway_order_id,provider_payment_id,amount_minor,status,session_id
            FROM commercial_registration_orders WHERE registration_id=$1 AND (id=$2 OR $1=$2) AND linked_order_id IS NULL FOR UPDATE")
            .bind(scope_id).bind(order_id).fetch_optional(&mut **tx).await?
    } else if kind == "plant" {
        sqlx::query("SELECT id FROM rmc_plants WHERE id=$1 FOR UPDATE")
            .bind(scope_id)
            .execute(&mut **tx)
            .await?;
        sqlx::query(
            "SELECT id,gateway_order_id,provider_payment_id,amount_minor,status,session_id
            FROM commercial_live_orders WHERE plant_id=$1 AND id=$2 FOR UPDATE",
        )
        .bind(scope_id)
        .bind(order_id)
        .fetch_optional(&mut **tx)
        .await?
    } else {
        return Err(AppError::NotFound("Unknown commercial refund scope".into()));
    };
    let row =
        row.ok_or_else(|| AppError::NotFound("Commercial payment not found in this scope".into()))?;
    Ok(Target {
        id: row.get("id"),
        registration,
        gateway: row.get("gateway_order_id"),
        payment: row.get("provider_payment_id"),
        session: row.get("session_id"),
        minor: row.get("amount_minor"),
        status: row.get("status"),
    })
}

impl Target {
    fn verified(&self) -> Result<&str, AppError> {
        let status_ok = if self.registration {
            matches!(self.status.as_str(), "PAID_AWAITING_APPROVAL" | "REVIEW")
        } else {
            self.status == "VERIFIED"
        };
        self.payment
            .as_deref()
            .filter(|_| status_ok)
            .ok_or_else(|| AppError::Conflict("Independently verified payment required".into()))
    }
}

async fn records(
    tx: &mut Tx<'_>,
    target: &Target,
    admin: Uuid,
    available: bool,
) -> Result<Value, AppError> {
    let requests: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',id,'amount_minor',amount_minor,'status',status,
         'reason',reason,'decision_reason',decision_reason,'requested_at',requested_at,
         'merchant_refund_id',merchant_refund_id,'provider_refund_id',provider_refund_id,
         'provider_status',provider_status,'refund_arn',refund_arn,'last_checked_at',last_checked_at,
         'can_decide',requested_by<>$2 AND status='REQUESTED')
         FROM commercial_refund_requests WHERE gateway_order_id=$1 ORDER BY requested_at DESC LIMIT 30",
    ).bind(&target.gateway).bind(admin).fetch_all(&mut **tx).await?;
    let refunded: i64 = sqlx::query_scalar("SELECT COALESCE(sum(amount_minor),0)::bigint
        FROM commercial_provider_exceptions WHERE gateway_order_id=$1 AND kind='REFUND' AND provider_status='SUCCESS'")
        .bind(&target.gateway).fetch_one(&mut **tx).await?;
    Ok(
        json!({"order_id":target.id,"payment_status":target.status,"paid_minor":target.minor,
        "remaining_minor":target.minor.saturating_sub(refunded),"execution_enabled":available,
        "verified":target.verified().is_ok(),"provider":if razorpay::is_order(&target.gateway) {"razorpay"} else {"cashfree"},"requests":requests}),
    )
}

pub async fn list(
    State(state): State<AppState>,
    admin: WebAdmin,
    headers: HeaderMap,
    Path(scope): Path<Scope>,
) -> Result<impl IntoResponse, AppError> {
    authorize(&state, &admin, &headers, false).await?;
    let mut tx = state.db.begin().await?;
    let t = target(&mut tx, &scope).await?;
    let result = records(&mut tx, &t, admin.user_id, enabled(&state, &t.gateway)).await?;
    tx.commit().await?;
    Ok((crate::auth::NO_STORE, Json(result)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequestRefund {
    amount_minor: i64,
    reason: String,
}

pub async fn request(
    State(state): State<AppState>,
    admin: WebAdmin,
    headers: HeaderMap,
    Path(scope): Path<Scope>,
    Json(input): Json<RequestRefund>,
) -> Result<impl IntoResponse, AppError> {
    authorize(&state, &admin, &headers, true).await?;
    let why = reason(&input.reason)?;
    let mut tx = state.db.begin().await?;
    let t = target(&mut tx, &scope).await?;
    let payment = t.verified()?;
    if input.amount_minor <= 0 || input.amount_minor > t.minor {
        return Err(AppError::BadRequest("Invalid refund amount".into()));
    }
    let reserved: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM commercial_refund_requests
        WHERE gateway_order_id=$1 AND status IN ('REQUESTED','SUBMITTING','UNCERTAIN','PENDING'))",
    )
    .bind(&t.gateway)
    .fetch_one(&mut *tx)
    .await?;
    if reserved {
        return Err(AppError::Conflict(
            "Resolve the existing refund instruction first".into(),
        ));
    }
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO commercial_refund_requests(id,live_order_id,registration_order_id,
        gateway_order_id,payment_id,merchant_refund_id,amount_minor,reason,requested_by)
        VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9)",
    )
    .bind(id)
    .bind((!t.registration).then_some(t.id))
    .bind(t.registration.then_some(t.id))
    .bind(&t.gateway)
    .bind(payment)
    .bind(format!("tmr{}", id.simple()))
    .bind(input.amount_minor)
    .bind(why)
    .bind(admin.user_id)
    .execute(&mut *tx)
    .await?;
    audit(
        &mut tx,
        admin.user_id,
        id,
        "commercial.refund.request",
        json!({"amount_minor":input.amount_minor,"reason":why}),
    )
    .await?;
    tx.commit().await?;
    Ok((
        crate::auth::NO_STORE,
        Json(json!({"id":id,"status":"REQUESTED"})),
    ))
}

async fn audit(
    tx: &mut Tx<'_>,
    actor: Uuid,
    id: Uuid,
    action: &str,
    metadata: Value,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
        VALUES($1,$2,'commercial_refund',$3,$4)",
    )
    .bind(actor)
    .bind(action)
    .bind(id.to_string())
    .bind(metadata)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn validate_remaining(
    tx: &mut Tx<'_>,
    t: &Target,
    keys: &(String, String),
    amount: i64,
) -> Result<(), AppError> {
    let payment = t.verified()?;
    if razorpay::is_order(&t.gateway) {
        razorpay::assert_session(
            &t.gateway,
            t.session
                .as_deref()
                .ok_or_else(|| AppError::Conflict("Missing provider order".into()))?,
        )
        .await?;
    }
    let order = get(keys, &t.gateway, "").await?;
    if !order_matches(&order, &t.gateway, t.minor) || order["order_status"].as_str() != Some("PAID")
    {
        return Err(AppError::Conflict(
            "Provider has not confirmed the original order".into(),
        ));
    }
    let payments = get(keys, &t.gateway, "/payments").await?;
    let valid = payments
        .as_array()
        .ok_or_else(|| AppError::Conflict("Payment list unavailable".into()))?
        .iter()
        .filter(|p| {
            p["order_id"].as_str() == Some(t.gateway.as_str())
                && p["payment_status"].as_str() == Some("SUCCESS")
        })
        .collect::<Vec<_>>();
    if valid.len() != 1
        || payment_ref(&valid[0]["cf_payment_id"]).as_deref() != Some(payment)
        || valid[0]["payment_currency"].as_str() != Some("INR")
        || refund_minor(&valid[0]["payment_amount"]) != Some(t.minor)
    {
        return Err(AppError::Conflict(
            "Original payment identity requires review".into(),
        ));
    }
    let refunds = get(keys, &t.gateway, "/refunds").await?;
    let disputes = get(keys, &t.gateway, "/disputes").await?;
    let entries = provider_exceptions(&refunds, &disputes, &t.gateway, payment, t.minor)?;
    if entries.iter().any(|e| {
        (e.kind == "DISPUTE" && e.requires_review)
            || (e.kind == "REFUND"
                && !matches!(
                    e.status.as_str(),
                    "SUCCESS" | "CANCELLED" | "FAILED" | "REJECTED"
                ))
    }) {
        return Err(AppError::Conflict(
            "Resolve existing pending refund or dispute before creating another refund".into(),
        ));
    }
    let known: Vec<String> = sqlx::query_scalar(
        "SELECT provider_id FROM commercial_provider_exceptions
        WHERE gateway_order_id=$1 AND kind='REFUND' AND provider_status='SUCCESS'",
    )
    .bind(&t.gateway)
    .fetch_all(&mut **tx)
    .await?;
    if known.iter().any(|id| {
        !entries
            .iter()
            .any(|e| e.kind == "REFUND" && e.status == "SUCCESS" && &e.id == id)
    }) {
        return Err(AppError::Conflict(
            "Previous refund is missing from provider response".into(),
        ));
    }
    let unresolved: Vec<(String,String)>=sqlx::query_as("SELECT kind,provider_id FROM commercial_provider_exceptions
        WHERE gateway_order_id=$1 AND requires_review AND NOT (kind='REFUND' AND provider_status='SUCCESS')")
        .bind(&t.gateway).fetch_all(&mut **tx).await?;
    if unresolved
        .iter()
        .any(|(kind, id)| !entries.iter().any(|e| e.kind == kind && &e.id == id))
    {
        return Err(AppError::Conflict(
            "Unresolved provider exception is missing from the latest response".into(),
        ));
    }
    let prior: Vec<String> = sqlx::query_scalar(
        "SELECT provider_refund_id FROM commercial_refund_requests
        WHERE gateway_order_id=$1 AND status='SUCCESS'",
    )
    .bind(&t.gateway)
    .fetch_all(&mut **tx)
    .await?;
    if prior.iter().any(|id| {
        !entries
            .iter()
            .any(|e| e.kind == "REFUND" && e.status == "SUCCESS" && &e.id == id)
    }) {
        return Err(AppError::Conflict(
            "Previous refund instruction is missing from provider response".into(),
        ));
    }
    let total: i64 = entries
        .iter()
        .filter(|e| e.kind == "REFUND" && e.status == "SUCCESS")
        .map(|e| e.amount)
        .sum();
    if amount <= 0 || amount > t.minor.saturating_sub(total) {
        return Err(AppError::Conflict(
            "Requested refund exceeds the remaining verified payment".into(),
        ));
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecideRefund {
    approve: bool,
    reason: String,
}

pub async fn decide(
    State(state): State<AppState>,
    admin: WebAdmin,
    headers: HeaderMap,
    Path((kind, scope_id, order_id, id)): Path<(String, Uuid, Uuid, Uuid)>,
    Json(input): Json<DecideRefund>,
) -> Result<impl IntoResponse, AppError> {
    authorize(&state, &admin, &headers, true).await?;
    let why = reason(&input.reason)?;
    let scope = (kind, scope_id, order_id);
    let mut tx = state.db.begin().await?;
    let t = target(&mut tx, &scope).await?;
    let row = sqlx::query(
        "SELECT requested_by,status,amount_minor,merchant_refund_id,payment_id
        FROM commercial_refund_requests WHERE id=$1 AND gateway_order_id=$2 FOR UPDATE",
    )
    .bind(id)
    .bind(&t.gateway)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::NotFound("Refund request not found".into()))?;
    if row.get::<Uuid, _>("requested_by") == admin.user_id {
        return Err(AppError::Forbidden(
            "A different authorized administrator must decide this refund".into(),
        ));
    }
    if row.get::<String, _>("status") != "REQUESTED" {
        return Err(AppError::Conflict(
            "This request has already been decided; reconcile the existing refund".into(),
        ));
    }
    let amount: i64 = row.get("amount_minor");
    let merchant_ref: String = row.get("merchant_refund_id");
    let payment: String = row.get("payment_id");
    let keys = if input.approve {
        if !enabled(&state, &t.gateway) {
            return Err(AppError::Conflict(
                "Live refund execution is disabled".into(),
            ));
        }
        if t.verified()? != payment {
            return Err(AppError::Conflict("Payment identity changed".into()));
        }
        let keys = live_keys(&state)?;
        validate_remaining(&mut tx, &t, &keys, amount).await?;
        Some(keys)
    } else {
        None
    };
    let status = if input.approve {
        "SUBMITTING"
    } else {
        "DECLINED"
    };
    sqlx::query("UPDATE commercial_refund_requests SET status=$2,decided_by=$3,decision_reason=$4,decided_at=clock_timestamp() WHERE id=$1")
        .bind(id).bind(status).bind(admin.user_id).bind(why).execute(&mut *tx).await?;
    audit(
        &mut tx,
        admin.user_id,
        id,
        if input.approve {
            "commercial.refund.approve"
        } else {
            "commercial.refund.decline"
        },
        json!({"reason":why,"amount_minor":amount}),
    )
    .await?;
    if input.approve && !t.registration {
        sqlx::query("UPDATE commercial_live_entitlements SET refund_review=TRUE WHERE order_id=$1")
            .bind(t.id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    if let Some(keys) = keys {
        // The instruction is committed BEFORE the network call. On timeout,
        // never send a new refund ID or automatically repeat a financial POST.
        if razorpay::is_order(&t.gateway) {
            // An uncertain POST stays bound to the original instruction and
            // stable idempotency key. Never fall back to another provider.
            let _ = razorpay::submit_refund(&payment, &merchant_ref, amount, &id.to_string()).await;
        } else {
            require_cashfree(&keys)?;
            let response=cashfree_sandbox::http()?.post(format!("{API}/orders/{}/refunds",t.gateway))
                .header("x-client-id",&keys.0).header("x-client-secret",&keys.1).header("x-api-version",VERSION)
                .header("x-idempotency-key",id.to_string()).json(&json!({"refund_id":merchant_ref,
                    "refund_amount":amount as f64/100.0,"refund_note":"TrackMyRMC authorized commercial refund","refund_speed":"STANDARD"}))
                .send().await;
            drop(response);
        }
        // Acknowledge uncertainty until independently fetched provider evidence exists.
        sqlx::query(
            "UPDATE commercial_refund_requests SET status='UNCERTAIN'
            WHERE id=$1 AND status='SUBMITTING'",
        )
        .bind(id)
        .execute(&state.db)
        .await?;
        if let Ok(value) = get(&keys, &t.gateway, &format!("/refunds/{merchant_ref}")).await {
            let mut tx = state.db.begin().await?;
            target(&mut tx, &scope).await?;
            sync_from_list(&mut tx, &t.gateway, &payment, &json!([value])).await?;
            tx.commit().await?;
        }
    }
    let current: String =
        sqlx::query_scalar("SELECT status FROM commercial_refund_requests WHERE id=$1")
            .bind(id)
            .fetch_one(&state.db)
            .await?;
    Ok((
        crate::auth::NO_STORE,
        Json(json!({"id":id,"status":current})),
    ))
}

/// Only an independently fetched refund object can advance an approved request.
/// Called by both regular reconciliation workers and explicit status checks.
pub(super) async fn sync_from_list(
    tx: &mut Tx<'_>,
    gateway: &str,
    payment: &str,
    refunds: &Value,
) -> Result<(), AppError> {
    let entries = refunds
        .as_array()
        .ok_or_else(|| AppError::Conflict("Refund list unavailable".into()))?;
    for value in entries {
        let Some(reference) = value["refund_id"].as_str() else {
            continue;
        };
        if !reference.starts_with("tmr") {
            continue;
        }
        let row=sqlx::query("SELECT id,amount_minor,live_order_id,registration_order_id,payment_id,status
            FROM commercial_refund_requests WHERE gateway_order_id=$1 AND merchant_refund_id=$2 FOR UPDATE")
            .bind(gateway).bind(reference).fetch_optional(&mut **tx).await?;
        let Some(row) = row else {
            continue;
        };
        let id: Uuid = row.get("id");
        let previous: String = row.get("status");
        if !matches!(previous.as_str(), "SUBMITTING" | "UNCERTAIN" | "PENDING") {
            continue;
        }
        let amount: i64 = row.get("amount_minor");
        if row.get::<String, _>("payment_id") != payment
            || payment_ref(&value["cf_payment_id"]).as_deref() != Some(payment)
            || value["order_id"].as_str() != Some(gateway)
            || value["refund_currency"].as_str() != Some("INR")
            || refund_minor(&value["refund_amount"]) != Some(amount)
        {
            return Err(AppError::Conflict(
                "Refund instruction identity mismatch".into(),
            ));
        }
        let provider = payment_ref(&value["cf_refund_id"])
            .ok_or_else(|| AppError::Conflict("Provider refund ID unavailable".into()))?;
        let raw = value["refund_status"]
            .as_str()
            .filter(|s| {
                !s.is_empty()
                    && s.len() <= 100
                    && s.bytes().all(|b| b.is_ascii_uppercase() || b == b'_')
            })
            .ok_or_else(|| AppError::Conflict("Provider refund status unavailable".into()))?;
        let status = match raw {
            "SUCCESS" => "SUCCESS",
            "FAILED" => "FAILED",
            "REJECTED" => "REJECTED",
            "CANCELLED" => "CANCELLED",
            _ => "PENDING",
        };
        // Persist independently fetched evidence immediately, including the
        // payer-visible ledger, rather than waiting for the periodic worker.
        let exception=sqlx::query("INSERT INTO commercial_provider_exceptions(gateway_order_id,kind,provider_id,payment_id,amount_minor,provider_status,requires_review)
            VALUES($1,'REFUND',$2,$3,$4,$5,$6)
            ON CONFLICT(kind,provider_id) DO UPDATE SET provider_status=CASE WHEN commercial_provider_exceptions.provider_status='SUCCESS' THEN 'SUCCESS' ELSE EXCLUDED.provider_status END,
                requires_review=CASE WHEN commercial_provider_exceptions.provider_status='SUCCESS' THEN TRUE ELSE EXCLUDED.requires_review END,last_checked_at=clock_timestamp()
            WHERE commercial_provider_exceptions.gateway_order_id=EXCLUDED.gateway_order_id
              AND commercial_provider_exceptions.payment_id=EXCLUDED.payment_id
              AND commercial_provider_exceptions.amount_minor=EXCLUDED.amount_minor")
            .bind(gateway).bind(&provider).bind(payment).bind(amount).bind(raw)
            .bind(!matches!(status,"FAILED"|"CANCELLED"|"REJECTED")).execute(&mut **tx).await?;
        if exception.rows_affected() != 1 {
            return Err(AppError::Conflict(
                "Refund provider identity already bound".into(),
            ));
        }
        if let Some(order) = row.get::<Option<Uuid>, _>("live_order_id") {
            let ledger_status = match status {
                "REJECTED" => "FAILED",
                _ => status,
            };
            let ledger=sqlx::query("INSERT INTO commercial_live_refunds(provider_refund_id,order_id,provider_payment_id,amount_minor,status)
                VALUES($1,$2,$3,$4,$5) ON CONFLICT(provider_refund_id) DO UPDATE SET
                    status=CASE WHEN commercial_live_refunds.status='SUCCESS' THEN 'SUCCESS' ELSE EXCLUDED.status END,last_checked_at=clock_timestamp()
                WHERE commercial_live_refunds.order_id=EXCLUDED.order_id
                AND commercial_live_refunds.provider_payment_id=EXCLUDED.provider_payment_id
                AND commercial_live_refunds.amount_minor=EXCLUDED.amount_minor")
                .bind(&provider).bind(order).bind(payment).bind(amount).bind(ledger_status).execute(&mut **tx).await?;
            if ledger.rows_affected() != 1 {
                return Err(AppError::Conflict(
                    "Refund ledger identity already bound".into(),
                ));
            }
        }
        let arn = value["refund_arn"].as_str().filter(|s| {
            !s.is_empty()
                && s.len() <= 100
                && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        });
        sqlx::query(
            "UPDATE commercial_refund_requests SET status=$2,provider_refund_id=$3,
            provider_status=$4,refund_arn=$5,last_checked_at=clock_timestamp() WHERE id=$1",
        )
        .bind(id)
        .bind(status)
        .bind(provider)
        .bind(raw)
        .bind(arn)
        .execute(&mut **tx)
        .await?;
        if status == "SUCCESS" {
            // Immutable payment/invoice records are retained. This is a refund
            // confirmation, not a GST credit note or proof of bank credit.
            sqlx::query("INSERT INTO commercial_live_outbox(event_key,plant_id,order_id,recipient_user,recipient,subject,body)
                SELECT 'refund-success/'||$1::uuid::text,o.plant_id,o.id,o.payer_id,o.billing_email,
                'TrackMyRMC refund confirmed by payment provider',
                'Refund INR '||to_char($2::bigint::numeric/100,'FM999999990.00')||' confirmed by the payment provider. Bank credit may take additional time. Reference: '||$3::text
                FROM commercial_live_orders o WHERE o.id=$4 ON CONFLICT(event_key) DO NOTHING")
                .bind(id).bind(amount).bind(reference).bind(row.get::<Option<Uuid>,_>("live_order_id")).execute(&mut **tx).await?;
            sqlx::query("INSERT INTO commercial_live_outbox(event_key,registration_id,recipient,subject,body)
                SELECT 'refund-success/'||$1::uuid::text,o.registration_id,o.billing_email,
                'TrackMyRMC registration refund confirmed by payment provider',
                'Refund INR '||to_char($2::bigint::numeric/100,'FM999999990.00')||' confirmed by the payment provider. Bank credit may take additional time. Reference: '||$3::text
                FROM commercial_registration_orders o WHERE o.id=$4 ON CONFLICT(event_key) DO NOTHING")
                .bind(id).bind(amount).bind(reference).bind(row.get::<Option<Uuid>,_>("registration_order_id")).execute(&mut **tx).await?;
        }
    }
    Ok(())
}

pub async fn refresh(
    State(state): State<AppState>,
    admin: WebAdmin,
    headers: HeaderMap,
    Path((kind, scope_id, order_id, id)): Path<(String, Uuid, Uuid, Uuid)>,
) -> Result<impl IntoResponse, AppError> {
    authorize(&state, &admin, &headers, false).await?;
    let keys = live_keys(&state)?;
    let mut tx = state.db.begin().await?;
    let t = target(&mut tx, &(kind, scope_id, order_id)).await?;
    let row = sqlx::query(
        "SELECT merchant_refund_id,status,payment_id FROM commercial_refund_requests
        WHERE id=$1 AND gateway_order_id=$2 FOR UPDATE",
    )
    .bind(id)
    .bind(&t.gateway)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::NotFound("Refund request not found".into()))?;
    if matches!(
        row.get::<String, _>("status").as_str(),
        "SUBMITTING" | "UNCERTAIN" | "PENDING"
    ) {
        let reference: String = row.get("merchant_refund_id");
        let payment: String = row.get("payment_id");
        if razorpay::is_order(&t.gateway) {
            razorpay::assert_session(
                &t.gateway,
                t.session
                    .as_deref()
                    .ok_or_else(|| AppError::Conflict("Missing provider order".into()))?,
            )
            .await?;
        }
        let value = get(&keys, &t.gateway, &format!("/refunds/{reference}")).await?;
        sync_from_list(&mut tx, &t.gateway, &payment, &json!([value])).await?;
    }
    let result = records(&mut tx, &t, admin.user_id, enabled(&state, &t.gateway)).await?;
    tx.commit().await?;
    Ok((crate::auth::NO_STORE, Json(result)))
}
