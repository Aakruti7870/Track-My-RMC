//! Razorpay production adapter. The merchant receipt is immutable and shared
//! with the existing billing ledger. Normalize verified provider responses
//! into the internal billing evidence contract, never callback payloads.
use super::{cashfree_sandbox, flag};
use crate::error::AppError;
use hmac::{Hmac, Mac};
use serde_json::{json, Value};
use sha2::Sha256;

const API: &str = "https://api.razorpay.com/v1";

pub(super) fn is_order(receipt: &str) -> bool {
    receipt
        .strip_prefix("rzl_")
        .or_else(|| receipt.strip_prefix("rzr_"))
        .is_some_and(|s| {
            s.len() == 32
                && s.bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        })
}

pub(super) fn provider_id(value: &str, prefix: &str) -> bool {
    value.strip_prefix(prefix).is_some_and(|s| {
        !s.is_empty() && s.len() <= 80 && s.bytes().all(|b| b.is_ascii_alphanumeric())
    })
}

pub(super) fn keys() -> Result<(String, String), AppError> {
    let id = std::env::var("RAZORPAY_LIVE_KEY_ID").unwrap_or_default();
    let secret = std::env::var("RAZORPAY_LIVE_KEY_SECRET").unwrap_or_default();
    if !flag("RAZORPAY_LIVE_RECONCILE_ENABLED")
        || !provider_id(&id, "rzp_live_")
        || secret.len() < 16
    {
        return Err(AppError::Conflict(
            "Razorpay production reconciliation unavailable".into(),
        ));
    }
    Ok((id, secret))
}

pub(super) fn checkout_key() -> Result<String, AppError> {
    if !flag("RAZORPAY_LIVE_ENABLED")
        || std::env::var("RAZORPAY_WEBHOOK_SECRET")
            .unwrap_or_default()
            .len()
            < 16
    {
        return Err(AppError::Conflict(
            "Razorpay production checkout unavailable".into(),
        ));
    }
    Ok(keys()?.0)
}

fn error() -> AppError {
    AppError::Conflict(
        "Razorpay provider verification unavailable; reconcile the same order".into(),
    )
}

async fn decode(response: reqwest::Response) -> Result<Value, AppError> {
    if !response.status().is_success() {
        return Err(error());
    }
    response.json().await.map_err(|_| error())
}

async fn request(path: &str, query: &[(&str, String)]) -> Result<Value, AppError> {
    let keys = keys()?;
    let response = cashfree_sandbox::http()?
        .get(format!("{API}/{path}"))
        .query(query)
        .basic_auth(&keys.0, Some(&keys.1))
        .send()
        .await
        .map_err(|_| error())?;
    decode(response).await
}

fn items(value: &Value) -> Result<&Vec<Value>, AppError> {
    let list = value["items"].as_array().ok_or_else(error)?;
    if value["entity"].as_str() != Some("collection")
        || value["count"].as_u64() != Some(list.len() as u64)
    {
        return Err(error());
    }
    Ok(list)
}

fn order_identity(value: &Value, receipt: &str) -> bool {
    value["entity"].as_str() == Some("order")
        && value["receipt"].as_str() == Some(receipt)
        && value["currency"].as_str() == Some("INR")
        && value["amount"]
            .as_i64()
            .is_some_and(|v| (100..=100000000).contains(&v))
        && value["id"]
            .as_str()
            .is_some_and(|v| provider_id(v, "order_"))
}

async fn find_order(receipt: &str) -> Result<Option<Value>, AppError> {
    if !is_order(receipt) {
        return Err(error());
    }
    let response = request(
        "orders",
        &[("receipt", receipt.to_owned()), ("count", "100".to_owned())],
    )
    .await?;
    let list = items(&response)?;
    match list.as_slice() {
        [] => Ok(None),
        [order] if order_identity(order, receipt) => Ok(Some(order.clone())),
        _ => Err(error()),
    }
}

/// Recover an existing provider order after an uncertain response. Never POST
/// or create a new order during reconciliation.
pub(super) async fn recover_session(
    receipt: &str,
    amount: i64,
) -> Result<Option<String>, AppError> {
    let Some(order) = find_order(receipt).await? else {
        return Ok(None);
    };
    if order["amount"].as_i64() != Some(amount) {
        return Err(error());
    }
    let id = order["id"].as_str().ok_or_else(error)?;
    assert_session(receipt, id).await?;
    Ok(Some(id.to_owned()))
}

pub(super) async fn create_session(receipt: &str, amount: i64) -> Result<String, AppError> {
    checkout_key()?;
    if !(100..=100000000).contains(&amount) || !is_order(receipt) {
        return Err(error());
    }
    let value = if let Some(order) = find_order(receipt).await? {
        order
    } else {
        let keys = keys()?;
        let response=cashfree_sandbox::http()?.post(format!("{API}/orders"))
            .basic_auth(&keys.0,Some(&keys.1))
            .json(&json!({"amount":amount,"currency":"INR","receipt":receipt,"partial_payment":false}))
            .send().await.map_err(|_|error())?;
        decode(response).await?
    };
    if !order_identity(&value, receipt) || value["amount"].as_i64() != Some(amount) {
        return Err(error());
    }
    value["id"].as_str().map(str::to_owned).ok_or_else(error)
}

async fn order(receipt: &str) -> Result<Value, AppError> {
    let found = find_order(receipt).await?.ok_or_else(error)?;
    let id = found["id"].as_str().ok_or_else(error)?;
    let actual = request(&format!("orders/{id}"), &[]).await?;
    if !order_identity(&actual, receipt)
        || actual["id"].as_str() != Some(id)
        || actual["amount"] != found["amount"]
    {
        return Err(error());
    }
    Ok(actual)
}

pub(super) async fn assert_session(receipt: &str, session: &str) -> Result<(), AppError> {
    if !is_order(receipt) || !provider_id(session, "order_") {
        return Err(error());
    }
    let actual = request(&format!("orders/{session}"), &[]).await?;
    if !order_identity(&actual, receipt) || actual["id"].as_str() != Some(session) {
        return Err(error());
    }
    Ok(())
}

// Bounded full pagination. Never silently treat a truncated list as empty.
async fn all(path: &str) -> Result<Vec<Value>, AppError> {
    let mut result = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for page in 0..20 {
        let response = request(
            path,
            &[
                ("count", "100".to_owned()),
                ("skip", (page * 100).to_string()),
            ],
        )
        .await?;
        let list = items(&response)?;
        if list.len() > 100 {
            return Err(error());
        }
        for v in list {
            let id = v["id"].as_str().ok_or_else(error)?;
            if !seen.insert(id.to_owned()) {
                return Err(error());
            }
            result.push(v.clone());
        }
        if list.len() < 100 {
            return Ok(result);
        }
    }
    Err(error())
}

fn valid_captured(p: &Value, order_id: &str, amount: i64) -> bool {
    p["entity"].as_str() == Some("payment")
        && p["id"].as_str().is_some_and(|s| provider_id(s, "pay_"))
        && p["order_id"].as_str() == Some(order_id)
        && p["currency"].as_str() == Some("INR")
        && p["amount"].as_i64() == Some(amount)
        && p["captured"].as_bool() == Some(true)
        && matches!(p["status"].as_str(), Some("captured" | "refunded"))
        && p["amount_refunded"]
            .as_i64()
            .is_some_and(|v| (0..=amount).contains(&v))
}

async fn captured(order: &Value) -> Result<Value, AppError> {
    let id = order["id"].as_str().ok_or_else(error)?;
    let amount = order["amount"].as_i64().ok_or_else(error)?;
    if order["status"].as_str() != Some("paid") || order["amount_paid"].as_i64() != Some(amount) {
        return Err(error());
    }
    let payments = all(&format!("orders/{id}/payments")).await?;
    let mut matched = payments.iter().filter(|p| valid_captured(p, id, amount));
    let candidate = matched.next().ok_or_else(error)?;
    if matched.next().is_some()
        || payments
            .iter()
            .filter(|p| p["captured"].as_bool() == Some(true))
            .count()
            != 1
    {
        return Err(error());
    }
    let payment_id = candidate["id"].as_str().ok_or_else(error)?;
    let payment = request(&format!("payments/{payment_id}"), &[]).await?;
    if payment["id"].as_str() != Some(payment_id) || !valid_captured(&payment, id, amount) {
        return Err(error());
    }
    Ok(payment)
}

fn major(amount: i64) -> Value {
    // The shared evidence contract expects INR decimal values. Amounts
    // originate as bounded integer paise and are checked exactly on ingestion.
    json!(amount as f64 / 100.0)
}

fn refund_evidence(v: &Value, receipt: &str, payment: &str, limit: i64) -> Result<Value, AppError> {
    let id = v["id"]
        .as_str()
        .filter(|s| provider_id(s, "rfnd_"))
        .ok_or_else(error)?;
    let amount = v["amount"]
        .as_i64()
        .filter(|a| (1..=limit).contains(a))
        .ok_or_else(error)?;
    if v["entity"].as_str() != Some("refund")
        || v["payment_id"].as_str() != Some(payment)
        || v["currency"].as_str() != Some("INR")
    {
        return Err(error());
    }
    let status = match v["status"].as_str() {
        Some("processed") => "SUCCESS",
        Some("pending") => "PENDING",
        Some("failed") => "FAILED",
        _ => return Err(error()),
    };
    let arn = ["arn", "rrn", "utr"]
        .iter()
        .find_map(|k| v["acquirer_data"][*k].as_str());
    Ok(
        json!({"cf_refund_id":id,"cf_payment_id":payment,"order_id":receipt,
        "refund_id":v["receipt"],"refund_amount":major(amount),"refund_currency":"INR",
        "refund_status":status,"refund_arn":arn}),
    )
}

fn dispute_evidence(
    v: &Value,
    receipt: &str,
    payment: &str,
    limit: i64,
) -> Result<Value, AppError> {
    let id = v["id"]
        .as_str()
        .filter(|s| provider_id(s, "disp_"))
        .ok_or_else(error)?;
    let amount = v["amount"]
        .as_i64()
        .filter(|a| (1..=limit).contains(a))
        .ok_or_else(error)?;
    if v["entity"].as_str() != Some("dispute")
        || v["payment_id"].as_str() != Some(payment)
        || v["currency"].as_str() != Some("INR")
    {
        return Err(error());
    }
    let raw = v["status"]
        .as_str()
        .filter(|s| {
            !s.is_empty() && s.len() <= 80 && s.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
        })
        .ok_or_else(error)?;
    let status = if raw == "won" {
        "DISPUTE_MERCHANT_WON".to_owned()
    } else {
        format!("DISPUTE_{}", raw.to_ascii_uppercase())
    };
    Ok(
        json!({"cf_dispute_id":id,"dispute_amount":major(amount),"dispute_status":status,
        "order_details":{"order_id":receipt,"cf_payment_id":payment},"dispute_amount_currency":"INR",
        "respond_by":v["respond_by"].as_i64().map(|n|n.to_string())}),
    )
}

pub(super) async fn get(receipt: &str, suffix: &str) -> Result<Value, AppError> {
    let order = order(receipt).await?;
    let amount = order["amount"].as_i64().ok_or_else(error)?;
    if suffix.is_empty() {
        let status = match order["status"].as_str() {
            Some("paid") if order["amount_paid"].as_i64() == Some(amount) => "PAID",
            Some("created" | "attempted") => "ACTIVE",
            _ => return Err(error()),
        };
        return Ok(
            json!({"order_id":receipt,"order_currency":"INR","order_amount":major(amount),"order_status":status}),
        );
    }
    let p = captured(&order).await?;
    let payment = p["id"].as_str().ok_or_else(error)?;
    if suffix == "/payments" {
        return Ok(
            json!([{"order_id":receipt,"cf_payment_id":payment,"payment_status":"SUCCESS",
            "payment_currency":"INR","payment_amount":major(amount)}]),
        );
    }
    if suffix == "/disputes" {
        // Fetch every page of the documented merchant dispute collection.
        // Filter by exact provider payment, not by a webhook's alleged amount.
        let mut entries = Vec::new();
        for v in all("disputes").await? {
            if v["entity"].as_str() != Some("dispute") || v["payment_id"].as_str().is_none() {
                return Err(error());
            }
            if v["payment_id"].as_str() == Some(payment) {
                entries.push(dispute_evidence(&v, receipt, payment, amount)?);
            }
        }
        return Ok(json!(entries));
    }
    if suffix == "/refunds" || suffix.starts_with("/refunds/") {
        let mut entries = Vec::new();
        let mut submitted = 0_i64;
        let mut successful = 0_i64;
        for v in all(&format!("payments/{payment}/refunds")).await? {
            let evidence = refund_evidence(&v, receipt, payment, amount)?;
            let minor = v["amount"].as_i64().ok_or_else(error)?;
            if evidence["refund_status"] != "FAILED" {
                submitted = submitted.checked_add(minor).ok_or_else(error)?;
            }
            if evidence["refund_status"] == "SUCCESS" {
                successful = successful.checked_add(minor).ok_or_else(error)?;
            }
            entries.push(evidence);
        }
        let provider_total = p["amount_refunded"].as_i64().ok_or_else(error)?;
        if submitted > amount || provider_total < successful || provider_total > submitted {
            return Err(error());
        }
        if let Some(reference) = suffix.strip_prefix("/refunds/") {
            let mut matches = entries
                .into_iter()
                .filter(|e| e["refund_id"].as_str() == Some(reference));
            let result = matches.next().ok_or_else(error)?;
            if matches.next().is_some() {
                return Err(error());
            }
            return Ok(result);
        }
        return Ok(json!(entries));
    }
    Err(error())
}

pub(super) async fn submit_refund(
    payment: &str,
    reference: &str,
    amount: i64,
    idempotency: &str,
) -> Result<(), AppError> {
    let keys = keys()?;
    if !flag("RAZORPAY_LIVE_REFUNDS_ENABLED") || !provider_id(payment, "pay_") || amount <= 0 {
        return Err(error());
    }
    let response = cashfree_sandbox::http()?
        .post(format!("{API}/payments/{payment}/refund"))
        .basic_auth(&keys.0, Some(&keys.1))
        .header("X-Refund-Idempotency", idempotency)
        .json(&json!({"amount":amount,"speed":"normal","receipt":reference}))
        .send()
        .await
        .map_err(|_| error())?;
    // Response is not used to mark a refund as processed.
    if !response.status().is_success() {
        return Err(error());
    }
    Ok(())
}

fn verify_hmac(secret: &str, message: &[u8], signature: &str) -> bool {
    if signature.len() != 64 || secret.len() < 16 {
        return false;
    }
    let Ok(bytes) = hex::decode(signature) else {
        return false;
    };
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret.as_bytes()) else {
        return false;
    };
    mac.update(message);
    mac.verify_slice(&bytes).is_ok()
}

pub(super) fn verify_checkout(order: &str, payment: &str, signature: &str) -> Result<(), AppError> {
    let keys = keys()?;
    if !provider_id(order, "order_")
        || !provider_id(payment, "pay_")
        || !verify_hmac(&keys.1, format!("{order}|{payment}").as_bytes(), signature)
    {
        return Err(AppError::BadRequest(
            "Invalid Razorpay payment signature".into(),
        ));
    }
    Ok(())
}

pub(super) fn verify_webhook(body: &[u8], signature: &str) -> bool {
    let secret = std::env::var("RAZORPAY_WEBHOOK_SECRET").unwrap_or_default();
    verify_hmac(&secret, body, signature)
}

pub(super) async fn payment_order(payment: &str) -> Result<String, AppError> {
    if !provider_id(payment, "pay_") {
        return Err(error());
    }
    let v = request(&format!("payments/{payment}"), &[]).await?;
    if v["entity"].as_str() != Some("payment") || v["id"].as_str() != Some(payment) {
        return Err(error());
    }
    v["order_id"]
        .as_str()
        .filter(|s| provider_id(s, "order_"))
        .map(str::to_owned)
        .ok_or_else(error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_identity_and_refund_evidence() {
        let r = "rzl_0123456789abcdef0123456789abcdef";
        assert!(is_order(r));
        assert!(!is_order("trmc_live_123"));
        let mut v = json!({"id":"rfnd_Test1","entity":"refund","payment_id":"pay_Test2",
            "currency":"INR","amount":12345,"status":"processed","receipt":"tmrtest"});
        let result = refund_evidence(&v, r, "pay_Test2", 20000).unwrap();
        assert_eq!(result["refund_status"], "SUCCESS");
        assert_eq!(result["refund_amount"], 123.45);
        assert!(refund_evidence(&v, r, "pay_Wrong", 20000).is_err());
        v["status"] = json!("unknown");
        assert!(refund_evidence(&v, r, "pay_Test2", 20000).is_err());
    }

    #[test]
    fn rejects_invalid_signature() {
        let mut mac = Hmac::<Sha256>::new_from_slice(b"synthetic-secret-for-test").unwrap();
        mac.update(b"order_ABC|pay_DEF");
        let signature = hex::encode(mac.finalize().into_bytes());
        assert!(verify_hmac(
            "synthetic-secret-for-test",
            b"order_ABC|pay_DEF",
            &signature
        ));
        assert!(!verify_hmac(
            "synthetic-secret-for-test",
            b"order_ABC|pay_XYZ",
            &signature
        ));
    }
}
