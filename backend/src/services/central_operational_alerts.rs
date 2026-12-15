//! Central operator alerts, independent of the ordinary customer and plant messages.
//! No live delivery is attempted from a business transaction.
use crate::{error::AppError, state::AppState};
use serde_json::{json, Value};
use sqlx::Row;
use uuid::Uuid;

struct Category {
    key: &'static str,
    enabled: &'static str,
    recipient: &'static str,
    template: &'static str,
    locale: &'static str,
    parameter_count: usize,
}

const CATEGORIES: [Category; 4] = [
    Category {
        key: "order",
        enabled: "ADMIN_ORDER_ALERT_ENABLED",
        recipient: "ADMIN_ORDER_ALERT_TO",
        template: "META_ADMIN_ORDER_TEMPLATE",
        locale: "META_ADMIN_ORDER_TEMPLATE_LOCALE",
        parameter_count: 5,
    },
    Category {
        key: "quotation",
        enabled: "ADMIN_QUOTATION_ALERT_ENABLED",
        recipient: "ADMIN_QUOTATION_ALERT_TO",
        template: "META_ADMIN_QUOTATION_TEMPLATE",
        locale: "META_ADMIN_QUOTATION_TEMPLATE_LOCALE",
        parameter_count: 6,
    },
    Category {
        key: "plant",
        enabled: "PLANT_OWNER_ALERT_WORKER_ENABLED",
        recipient: "PLANT_OWNER_ALERT_TO",
        template: "PLANT_OWNER_ALERT_TEMPLATE_NAME",
        locale: "PLANT_OWNER_ALERT_TEMPLATE_LOCALE",
        parameter_count: 3,
    },
    Category {
        key: "update",
        enabled: "ADMIN_EVENT_ALERT_ENABLED",
        recipient: "ADMIN_EVENT_ALERT_TO",
        template: "META_ADMIN_UPDATE_TEMPLATE",
        locale: "META_ADMIN_UPDATE_TEMPLATE_LOCALE",
        parameter_count: 3,
    },
];

fn enabled(key: &str) -> bool {
    std::env::var(key).ok().as_deref() == Some("true")
}

pub fn worker_enabled() -> bool {
    CATEGORIES.iter().any(|category| enabled(category.enabled))
}

fn valid_recipient(phone: &str) -> bool {
    phone.len() == 12 && phone.starts_with("91") && phone.bytes().all(|b| b.is_ascii_digit())
}

// Meta send payloads use digits, but the signed STOP handler stores +E.164.
pub(crate) async fn recipient_opted_out(
    db: &sqlx::PgPool,
    recipient: &str,
) -> Result<bool, AppError> {
    let normalized = super::dispatch_whatsapp::normalize_recipient(recipient)?;
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM whatsapp_marketing_opt_outs WHERE phone_e164=$1)",
    )
    .bind(normalized)
    .fetch_one(db)
    .await?)
}

fn valid_template(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 120
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn payload(phone: &str, template: &str, locale: &str, args: &[String], id: Uuid) -> Value {
    json!({
        "messaging_product": "whatsapp",
        "recipient_type": "individual",
        "to": phone,
        "type": "template",
        "biz_opaque_callback_data": format!("central-operational/{id}"),
        "template": {
            "name": template,
            "language": { "code": locale },
            "components": [{
                "type": "body",
                "parameters": args.iter().map(|arg| json!({
                    "type": "text", "text": arg
                })).collect::<Vec<_>>()
            }]
        }
    })
}

async fn notice_failure(state: &AppState, id: Uuid) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO notifications(user_id,title,body,notification_type,reference_id)
         SELECT u.id,'Central WhatsApp alert requires review',
                'Reference: '||a.reference||'. The request was saved; WhatsApp delivery was not confirmed.',
                'central_alert_delivery_review',a.id::text
         FROM central_operational_alerts a
         JOIN control_center_access c ON a.permission=ANY(c.permissions)
         JOIN users u ON u.id=c.user_id
         WHERE a.id=$1 AND c.approved AND u.role='central_admin' AND u.is_active
           AND NOT EXISTS(SELECT 1 FROM notifications n
                          WHERE n.user_id=u.id AND n.reference_id=a.id::text
                          AND n.notification_type='central_alert_delivery_review')",
    )
    .bind(id)
    .execute(&state.db)
    .await?;
    Ok(())
}

pub async fn tick(state: &AppState) -> Result<usize, AppError> {
    if !state.config.environment.eq_ignore_ascii_case("production") {
        return Ok(0);
    }
    // No automatic retry of an ambiguous POST (including a crashed worker).
    let stale: Vec<Uuid> = sqlx::query_scalar(
        "UPDATE central_operational_alerts
         SET status='UNCERTAIN',last_error='provider_outcome_unknown',updated_at=NOW()
         WHERE status='SENDING' AND attempted_at<NOW()-INTERVAL '5 minutes'
         RETURNING id",
    )
    .fetch_all(&state.db)
    .await?;
    for id in stale {
        notice_failure(state, id).await?;
    }
    sqlx::query(
        "UPDATE central_operational_alerts SET status='EXPIRED',updated_at=NOW()
         WHERE status='PENDING' AND created_at<NOW()-INTERVAL '24 hours'",
    )
    .execute(&state.db)
    .await?;

    let Some(token) = state.config.meta_whatsapp_token.as_deref() else {
        return Ok(0);
    };
    let Some(sender) = state.config.meta_whatsapp_phone_number_id.as_deref() else {
        return Ok(0);
    };
    if token.trim().is_empty() {
        return Ok(0);
    }
    let url = crate::routes::admin_whatsapp::meta_graph_endpoint(
        &state.config.meta_graph_api_version,
        sender,
        "messages",
    )?;
    let client = reqwest::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|_| AppError::InternalError("HTTP client unavailable".into()))?;
    let mut processed = 0;
    for category in &CATEGORIES {
        if !enabled(category.enabled) {
            continue;
        }
        let (Ok(recipient), Ok(template), Ok(locale)) = (
            std::env::var(category.recipient),
            std::env::var(category.template),
            std::env::var(category.locale),
        ) else {
            continue;
        };
        if !valid_recipient(&recipient) || !valid_template(&template) || locale != "en_US" {
            continue;
        }
        let pending: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM central_operational_alerts
             WHERE category=$1 AND status='PENDING' AND next_attempt_at<=NOW())",
        )
        .bind(category.key)
        .fetch_one(&state.db)
        .await?;
        if !pending {
            continue;
        }
        // Utility approval is checked against the actual sender's WABA.
        if super::whatsapp_service::require_approved_template(state, &template, &locale, "UTILITY")
            .await
            .is_err()
        {
            tracing::warn!(
                category = category.key,
                "Central alert template not verified"
            );
            continue;
        }
        for _ in 0..3 {
            let row = sqlx::query(
                "UPDATE central_operational_alerts SET status='SENDING',
                    attempts=attempts+1,attempted_at=NOW(),updated_at=NOW()
                 WHERE id=(SELECT id FROM central_operational_alerts
                           WHERE category=$1 AND status='PENDING' AND next_attempt_at<=NOW()
                           ORDER BY created_at,id LIMIT 1 FOR UPDATE SKIP LOCKED)
                 RETURNING id,parameters,attempts",
            )
            .bind(category.key)
            .fetch_optional(&state.db)
            .await?;
            let Some(row) = row else { break };
            let id: Uuid = row.get("id");
            let args: Vec<String> = row.get("parameters");
            let attempts: i32 = row.get("attempts");

            // Conservatively honor any explicit STOP for the operator destination.
            let stopped = recipient_opted_out(&state.db, &recipient).await?;
            if stopped {
                sqlx::query(
                    "UPDATE central_operational_alerts
                     SET status='SUPPRESSED',last_error='recipient_opted_out',updated_at=NOW()
                     WHERE id=$1 AND status='SENDING'",
                )
                .bind(id)
                .execute(&state.db)
                .await?;
                continue;
            }
            let (status, error, provider_id) = if args.len() != category.parameter_count {
                ("FAILED", Some("parameter_contract_mismatch"), None)
            } else {
                match client
                    .post(url.clone())
                    .bearer_auth(token)
                    .json(&payload(&recipient, &template, &locale, &args, id))
                    .send()
                    .await
                {
                    Ok(response) if response.status().is_success() => {
                        let result = response.json::<Value>().await.ok();
                        let provider_id = result
                            .as_ref()
                            .and_then(|v| v["messages"][0]["id"].as_str())
                            .filter(|id| super::whatsapp_service::valid_message_id(id))
                            .map(str::to_owned);
                        if provider_id.is_some() {
                            ("ACCEPTED", None, provider_id)
                        } else {
                            ("UNCERTAIN", Some("provider_outcome_unknown"), None)
                        }
                    }
                    Ok(response) if response.status().as_u16() == 429 && attempts < 3 => {
                        ("PENDING", Some("provider_rate_limited"), None)
                    }
                    Ok(response) if response.status().is_client_error() => {
                        ("FAILED", Some("provider_rejected"), None)
                    }
                    _ => ("UNCERTAIN", Some("provider_outcome_unknown"), None),
                }
            };
            sqlx::query(
                "UPDATE central_operational_alerts SET status=$2,last_error=$3,
                    provider_id=COALESCE(provider_id,$4),
                    next_attempt_at=NOW()+INTERVAL '2 minutes',updated_at=NOW()
                 WHERE id=$1 AND status='SENDING'",
            )
            .bind(id)
            .bind(status)
            .bind(error)
            .bind(provider_id)
            .execute(&state.db)
            .await?;
            if matches!(status, "FAILED" | "UNCERTAIN") {
                notice_failure(state, id).await?;
            }
            processed += 1;
        }
    }
    Ok(processed)
}

// Called only by the verified, sender-scoped Meta webhook.
pub async fn mark_provider_status(
    state: &AppState,
    provider_id: &str,
    status: &str,
    callback: Option<&str>,
) -> Result<(), AppError> {
    if !super::whatsapp_service::valid_message_id(provider_id) {
        return Ok(());
    }
    let status = match status {
        "sent" => "SENT",
        "delivered" => "DELIVERED",
        "read" => "READ",
        "failed" => "FAILED",
        _ => return Ok(()),
    };
    let callback_id = callback
        .and_then(|value| value.strip_prefix("central-operational/"))
        .and_then(|value| Uuid::parse_str(value).ok());
    let changed: Option<Uuid> = sqlx::query_scalar(
        "UPDATE central_operational_alerts SET status=$2,updated_at=NOW(),
           provider_id=COALESCE(provider_id,$1),
           last_error=CASE WHEN $2='FAILED' THEN 'provider_reported_failed' ELSE NULL END
         WHERE (provider_id=$1 OR (id=$3 AND provider_id IS NULL AND status IN ('SENDING','UNCERTAIN')))
           AND (
           ($2='SENT' AND status IN ('SENDING','UNCERTAIN','ACCEPTED')) OR
           ($2='DELIVERED' AND status IN ('SENDING','UNCERTAIN','ACCEPTED','SENT')) OR
           ($2='READ' AND status IN ('SENDING','UNCERTAIN','ACCEPTED','SENT','DELIVERED')) OR
           ($2='FAILED' AND status IN ('SENDING','UNCERTAIN','ACCEPTED','SENT')))
         RETURNING id",
    )
    .bind(provider_id)
    .bind(status)
    .bind(callback_id)
    .fetch_optional(&state.db)
    .await?;
    if let Some(id) = changed.filter(|_| status == "FAILED") {
        notice_failure(state, id).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_contracts_match_approved_parameter_order() {
        for category in &CATEGORIES {
            let args = (1..=category.parameter_count)
                .map(|n| n.to_string())
                .collect::<Vec<_>>();
            let value = payload("919000000000", "test_template", "en_US", &args, Uuid::nil());
            let parameters = value["template"]["components"][0]["parameters"]
                .as_array()
                .unwrap();
            assert_eq!(parameters.len(), category.parameter_count);
            for (i, param) in parameters.iter().enumerate() {
                assert_eq!(param["text"], (i + 1).to_string());
            }
        }
        assert!(valid_recipient("919000000000"));
        assert!(!valid_recipient("9000000000"));
        assert!(!valid_template("bad name"));
    }

    #[sqlx::test]
    async fn digits_only_operator_matches_signed_stop_e164(db: sqlx::PgPool) {
        assert!(!recipient_opted_out(&db, "919000000000").await.unwrap());
        sqlx::query(
            "INSERT INTO whatsapp_marketing_opt_outs(phone_e164,source)
             VALUES('+919000000000','whatsapp_stop')",
        )
        .execute(&db)
        .await
        .unwrap();
        for phone in ["919000000000", "+919000000000", "9000000000"] {
            assert!(recipient_opted_out(&db, phone).await.unwrap());
        }
        assert!(!recipient_opted_out(&db, "919000000001").await.unwrap());
        assert!(recipient_opted_out(&db, "invalid").await.is_err());
    }

    #[sqlx::test]
    async fn queue_is_idempotent_and_transactional(db: sqlx::PgPool) {
        let id = Uuid::new_v4();
        let query = "SELECT enqueue_central_operational_alert('orders',$1,'New customer order',
          'order','order.view','TEST-1',ARRAY['TEST-1','Plant','M25','6','Pending'],TRUE)";
        let mut tx = db.begin().await.unwrap();
        sqlx::query(query).bind(id).execute(&mut *tx).await.unwrap();
        tx.rollback().await.unwrap();
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM central_operational_alerts WHERE entity_id=$1",
        )
        .bind(id)
        .fetch_one(&db)
        .await
        .unwrap();
        assert_eq!(count, 0);
        for _ in 0..2 {
            sqlx::query(query).bind(id).execute(&db).await.unwrap();
        }
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM central_operational_alerts WHERE entity_id=$1 AND status='PENDING'",
        )
        .bind(id)
        .fetch_one(&db)
        .await
        .unwrap();
        assert_eq!(count, 1);
    }
}
