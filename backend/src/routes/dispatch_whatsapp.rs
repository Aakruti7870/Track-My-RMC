//! Explicit WhatsApp delivery consent, plant preferences and signed public trip view.
use crate::{
    auth::{middleware::check_role, AuthUser},
    error::AppError,
    security::shared_secret_matches,
    services::dispatch_whatsapp,
    state::AppState,
};
use axum::{
    body::Bytes,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use hmac::{Hmac, Mac};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::Sha256;
use std::collections::HashMap;
use uuid::Uuid;

#[derive(Deserialize)]
pub struct ConsentInput {
    pub phone: String,
    pub opted_in: bool,
    pub consent_source: String,
    #[serde(default)]
    pub marketing_opted_in: bool,
}

#[derive(Deserialize)]
pub struct CustomerConsentInput {
    pub opted_in: bool,
    #[serde(default)]
    pub marketing_opted_in: bool,
    // Only the separate, customer-initiated promotions button may withdraw a
    // previous STOP suppression. A routine delivery-toggle request cannot.
    #[serde(default)]
    pub marketing_consent_action: bool,
}

#[derive(Deserialize)]
pub struct PlantPreferenceInput {
    pub enabled: bool,
    pub marketing_enabled: Option<bool>,
}

#[derive(Clone, Copy)]
struct DeliveryConsent {
    opted_in: bool,
    marketing_opted_in: bool,
    explicit_marketing_action: bool,
}

async fn update_contact(
    state: &AppState,
    order_id: Uuid,
    actor_id: Uuid,
    phone: &str,
    choice: DeliveryConsent,
    source: &str,
) -> Result<(), AppError> {
    let DeliveryConsent {
        opted_in,
        marketing_opted_in,
        explicit_marketing_action,
    } = choice;
    let normalized = dispatch_whatsapp::normalize_recipient(phone)?;
    let mut tx = state.db.begin().await?;
    let suppressed: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM whatsapp_marketing_opt_outs WHERE phone_e164=$1)",
    )
    .bind(&normalized)
    .fetch_one(&mut *tx)
    .await?;
    if suppressed && marketing_opted_in && !(explicit_marketing_action && source == "customer_app")
    {
        return Err(AppError::Forbidden(
            "Customer opted out of promotions; customer must explicitly re-enable them".into(),
        ));
    }
    if explicit_marketing_action && source == "customer_app" {
        if marketing_opted_in {
            // Explicit positive action in the authenticated customer order UI.
            // CRM remains opted out until its own evidenced re-consent.
            sqlx::query("DELETE FROM whatsapp_marketing_opt_outs WHERE phone_e164=$1")
                .bind(&normalized)
                .execute(&mut *tx)
                .await?;
        } else {
            // A customer pressing "Stop Promotions" also means all their
            // existing orders and CRM campaigns, not only this order.
            sqlx::query(
                "INSERT INTO whatsapp_marketing_opt_outs(phone_e164,source)
                 VALUES($1,'customer_app')
                 ON CONFLICT(phone_e164) DO UPDATE SET
                   opted_out_at=NOW(),source='customer_app',updated_at=NOW()",
            )
            .bind(&normalized)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "UPDATE dispatch_whatsapp_contacts
                 SET marketing_opted_in=FALSE,
                     marketing_consent_recorded_at=NULL,updated_at=NOW()
                 WHERE phone_e164=$1",
            )
            .bind(&normalized)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "UPDATE dispatch_whatsapp_marketing_events SET
                   status='cancelled',last_error='recipient_opted_out',
                   updated_at=NOW()
                 WHERE order_id IN (SELECT order_id FROM dispatch_whatsapp_contacts
                                    WHERE phone_e164=$1)
                   AND status IN ('waiting_dispatch','needs_consent','pending')",
            )
            .bind(&normalized)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "UPDATE admin_marketing_contacts SET
                    consent_status='OPTED_OUT',consent_evidence='Customer app opt-out',
                    consent_recorded_at=NULL,updated_at=NOW()
                 WHERE phone_e164=$1",
            )
            .bind(&normalized)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "UPDATE admin_marketing_deliveries
                 SET status='cancelled',updated_at=NOW()
                 WHERE contact_id IN (SELECT id FROM admin_marketing_contacts
                                       WHERE phone_e164=$1)
                   AND status='pending'",
            )
            .bind(&normalized)
            .execute(&mut *tx)
            .await?;
        }
    }
    sqlx::query(
        "INSERT INTO dispatch_whatsapp_contacts
           (order_id,phone_e164,opted_in,marketing_opted_in,
            marketing_consent_recorded_at,consent_source,consent_actor_id)
         VALUES($1,$2,$3,$4,CASE WHEN $4 THEN NOW() ELSE NULL END,$5,$6)
         ON CONFLICT(order_id) DO UPDATE SET
           phone_e164=EXCLUDED.phone_e164,opted_in=EXCLUDED.opted_in,
           marketing_opted_in=EXCLUDED.marketing_opted_in,
           marketing_consent_recorded_at=EXCLUDED.marketing_consent_recorded_at,
           consent_source=EXCLUDED.consent_source,
           consent_actor_id=EXCLUDED.consent_actor_id,
           consent_recorded_at=NOW(),updated_at=NOW()",
    )
    .bind(order_id)
    .bind(normalized)
    .bind(opted_in)
    .bind(marketing_opted_in)
    .bind(source)
    .bind(actor_id)
    .execute(&mut *tx)
    .await?;
    // An existing load can be made eligible only inside a two-hour window.
    // Never recreate old or already provider-accepted events on preference changes.
    sqlx::query(
        "UPDATE dispatch_whatsapp_events SET
            status=CASE WHEN $2 THEN 'pending' ELSE 'needs_consent' END,
            updated_at=NOW()
         WHERE order_id=$1 AND status IN ('needs_consent','pending')",
    )
    .bind(order_id)
    .bind(opted_in)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE dispatch_whatsapp_marketing_events SET
           status=CASE WHEN $2 THEN 'pending' ELSE 'needs_consent' END,
           updated_at=NOW()
         WHERE order_id=$1 AND status IN ('needs_consent','pending')",
    )
    .bind(order_id)
    .bind(marketing_opted_in)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Staff must record *actual* delivery WhatsApp consent, not OS notification permission.
pub async fn staff_record_contact(
    State(state): State<AppState>,
    user: AuthUser,
    Path(order_id): Path<Uuid>,
    Json(input): Json<ConsentInput>,
) -> Result<impl IntoResponse, AppError> {
    check_role(
        &user,
        &["owner", "plant_owner", "dispatcher", "supervisor", "admin"],
    )?;
    super::loads_routes::ensure_order_access(&state, &user, order_id, false).await?;
    super::staff_module_permissions::require_order(
        &state,
        &user,
        order_id,
        "dispatch_queue",
        super::staff_module_permissions::Action::Edit,
    )
    .await?;
    if !matches!(
        input.consent_source.as_str(),
        "written_order" | "customer_phone" | "in_person"
    ) {
        return Err(AppError::BadRequest(
            "A real customer consent source is required".into(),
        ));
    }
    update_contact(
        &state,
        order_id,
        user.user_id,
        &input.phone,
        DeliveryConsent {
            opted_in: input.opted_in,
            marketing_opted_in: input.marketing_opted_in,
            explicit_marketing_action: false,
        },
        &input.consent_source,
    )
    .await?;
    Ok(Json(json!({"success": true, "opted_in": input.opted_in,
        "marketing_opted_in": input.marketing_opted_in})))
}

/// Registered customers may grant/revoke WhatsApp consent without staff involvement.
pub async fn customer_consent(
    State(state): State<AppState>,
    user: AuthUser,
    Path(order_id): Path<Uuid>,
    Json(input): Json<CustomerConsentInput>,
) -> Result<impl IntoResponse, AppError> {
    check_role(&user, &["customer"])?;
    let phone: String = sqlx::query_scalar(
        "SELECT u.phone FROM orders o JOIN users u ON u.id=o.customer_id
         WHERE o.id=$1 AND o.customer_id=$2",
    )
    .bind(order_id)
    .bind(user.user_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound("Customer order not found".into()))?;
    update_contact(
        &state,
        order_id,
        user.user_id,
        &phone,
        DeliveryConsent {
            opted_in: input.opted_in,
            marketing_opted_in: input.marketing_opted_in,
            explicit_marketing_action: input.marketing_consent_action,
        },
        "customer_app",
    )
    .await?;
    Ok(Json(json!({"success": true, "opted_in": input.opted_in,
        "marketing_opted_in": input.marketing_opted_in})))
}

pub async fn get_customer_consent(
    State(state): State<AppState>,
    user: AuthUser,
    Path(order_id): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    check_role(&user, &["customer"])?;
    let consent: Option<(bool, bool)> = sqlx::query_as(
        "SELECT COALESCE(c.opted_in,FALSE),COALESCE(c.marketing_opted_in,FALSE)
         FROM orders o LEFT JOIN dispatch_whatsapp_contacts c ON c.order_id=o.id
         WHERE o.id=$1 AND o.customer_id=$2",
    )
    .bind(order_id)
    .bind(user.user_id)
    .fetch_optional(&state.db)
    .await?;
    let (opted_in, marketing_opted_in) =
        consent.ok_or_else(|| AppError::NotFound("Order not found".into()))?;
    Ok(Json(
        json!({"opted_in": opted_in, "marketing_opted_in": marketing_opted_in}),
    ))
}

pub async fn get_owner_preference(
    State(state): State<AppState>,
    user: AuthUser,
    Path(plant_id): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    check_role(&user, &["owner", "plant_owner"])?;
    ensure_owner(&state, user.user_id, plant_id).await?;
    let enabled: bool = sqlx::query_scalar(
        "SELECT COALESCE((SELECT enabled FROM dispatch_whatsapp_plant_settings
         WHERE plant_id=$1),FALSE)",
    )
    .bind(plant_id)
    .fetch_one(&state.db)
    .await?;
    let preference_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM dispatch_whatsapp_plant_settings WHERE plant_id=$1)",
    )
    .bind(plant_id)
    .fetch_one(&state.db)
    .await?;
    let marketing_enabled: bool = sqlx::query_scalar(
        "SELECT COALESCE((SELECT marketing_enabled
         FROM dispatch_whatsapp_plant_settings WHERE plant_id=$1),FALSE)",
    )
    .bind(plant_id)
    .fetch_one(&state.db)
    .await?;
    let marketing_summary: Value = sqlx::query_scalar(
        "SELECT jsonb_build_object(
          'pending',COUNT(*) FILTER(WHERE status='pending'),
          'needs_consent',COUNT(*) FILTER(WHERE status='needs_consent'),
          'accepted',COUNT(*) FILTER(WHERE status='accepted'),
          'delivered',COUNT(*) FILTER(WHERE status IN ('delivered','read')),
          'needs_review',COUNT(*) FILTER(WHERE status IN ('failed','uncertain')),
          'skipped',COUNT(*) FILTER(WHERE status='skipped'))
         FROM dispatch_whatsapp_marketing_events WHERE plant_id=$1",
    )
    .bind(plant_id)
    .fetch_one(&state.db)
    .await?;
    let summary: Value = sqlx::query_scalar(
        "SELECT jsonb_build_object(
          'pending', COUNT(*) FILTER(WHERE status='pending'),
          'needs_consent',COUNT(*) FILTER(WHERE status='needs_consent'),
          'accepted',COUNT(*) FILTER(WHERE status='accepted'),
          'delivered',COUNT(*) FILTER(WHERE status IN ('delivered','read')),
          'needs_review',COUNT(*) FILTER(WHERE status IN ('failed','uncertain')))
         FROM dispatch_whatsapp_events WHERE plant_id=$1",
    )
    .bind(plant_id)
    .fetch_one(&state.db)
    .await?;
    Ok(Json(json!({
        "enabled": enabled,
        "preference_exists": preference_exists,
        "marketing_enabled": marketing_enabled,
        "marketing_worker_enabled": std::env::var("DISPATCH_WHATSAPP_MARKETING_ENABLED")
            .ok().as_deref() == Some("true"),
        "marketing_template_configured": std::env::var("META_MARKETING_TEMPLATE_NAME")
            .ok().is_some_and(|v| !v.trim().is_empty()),
        "marketing_summary": marketing_summary,
        "worker_enabled": std::env::var("DISPATCH_WHATSAPP_ENABLED")
            .ok().as_deref() == Some("true"),
        "template_configured": std::env::var("META_DISPATCH_TEMPLATE_NAME")
            .ok().is_some_and(|v| !v.trim().is_empty()),
        "summary": summary
    })))
}

async fn ensure_owner(state: &AppState, owner_id: Uuid, plant_id: Uuid) -> Result<(), AppError> {
    let active: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM rmc_plants
         WHERE id=$1 AND owner_id=$2 AND is_active=TRUE)",
    )
    .bind(plant_id)
    .bind(owner_id)
    .fetch_one(&state.db)
    .await?;
    if !active {
        return Err(AppError::Forbidden(
            "Active plant ownership required".into(),
        ));
    }
    Ok(())
}

pub async fn set_owner_preference(
    State(state): State<AppState>,
    user: AuthUser,
    Path(plant_id): Path<Uuid>,
    Json(input): Json<PlantPreferenceInput>,
) -> Result<impl IntoResponse, AppError> {
    check_role(&user, &["owner", "plant_owner"])?;
    ensure_owner(&state, user.user_id, plant_id).await?;
    sqlx::query(
        "INSERT INTO dispatch_whatsapp_plant_settings
             (plant_id,enabled,marketing_enabled,updated_by)
         VALUES($1,$2,COALESCE($3,FALSE),$4)
         ON CONFLICT(plant_id) DO UPDATE SET
         enabled=EXCLUDED.enabled,
         marketing_enabled=COALESCE($3,dispatch_whatsapp_plant_settings.marketing_enabled),
         updated_by=EXCLUDED.updated_by,updated_at=NOW()",
    )
    .bind(plant_id)
    .bind(input.enabled)
    .bind(input.marketing_enabled)
    .bind(user.user_id)
    .execute(&state.db)
    .await?;
    Ok(Json(json!({"success": true, "enabled": input.enabled,
        "marketing_enabled": input.marketing_enabled})))
}

async fn authorize_load_share(
    state: &AppState,
    user: &AuthUser,
    load_id: Uuid,
) -> Result<Uuid, AppError> {
    let row: (Uuid, Option<Uuid>) =
        sqlx::query_as("SELECT order_id,driver_id FROM order_loads WHERE id=$1")
            .bind(load_id)
            .fetch_optional(&state.db)
            .await?
            .ok_or_else(|| AppError::NotFound("Load not found".into()))?;
    if user.role == "driver" && row.1 == Some(user.user_id) {
        return Ok(row.0);
    }
    check_role(
        user,
        &[
            "owner",
            "plant_owner",
            "dispatcher",
            "supervisor",
            "fleet_manager",
            "admin",
        ],
    )?;
    super::loads_routes::ensure_order_access(state, user, row.0, false).await?;
    super::staff_module_permissions::require_order(
        state,
        user,
        row.0,
        "dispatch_queue",
        super::staff_module_permissions::Action::View,
    )
    .await?;
    Ok(row.0)
}

/// Public mobile-web view requires an unforgeable signed, short-lived link.
pub async fn public_trip(
    State(state): State<AppState>,
    Path((load_id, signature)): Path<(Uuid, String)>,
) -> Result<impl IntoResponse, AppError> {
    if !dispatch_whatsapp::verify_tracking_signature(load_id, &signature, &state.config.jwt_secret)
    {
        return Err(AppError::NotFound("Trip link invalid or expired".into()));
    }
    let data: Option<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object(
          'plant_name',p.name,'order_number',o.order_number,
          'grade',o.concrete_grade,'quantity_m3',l.quantity_m3::DOUBLE PRECISION,
          'status',UPPER(l.status),'tm_number',m.registration_number,
          'driver_name',d.full_name,'site_name',s.name,
          'challan_number',c.challan_number,'batch_time',c.batch_time,
          'location',CASE WHEN t.recorded_at > NOW()-INTERVAL '90 seconds'
            AND l.status IN ('dispatched','en_route','arrived','pouring')
            THEN jsonb_build_object('lat',t.latitude,'lng',t.longitude,'at',t.recorded_at)
            ELSE NULL END
        )
         FROM order_loads l JOIN orders o ON o.id=l.order_id
         JOIN rmc_plants p ON p.id=o.plant_id
         JOIN customer_sites s ON s.id=o.site_id
         JOIN transit_mixers m ON m.id=l.mixer_id
         JOIN users d ON d.id=l.driver_id
         JOIN challans c ON c.load_id=l.id
         LEFT JOIN LATERAL (
             SELECT latitude,longitude,recorded_at FROM gps_telemetry
             WHERE load_id=l.id AND mixer_id=l.mixer_id AND driver_id=l.driver_id
             ORDER BY recorded_at DESC LIMIT 1
         ) t ON TRUE
         WHERE l.id=$1 AND l.dispatched_at > NOW()-INTERVAL '72 hours'
           AND l.status NOT IN ('cancelled')
           AND (l.status NOT IN ('completed','delivered')
                OR COALESCE(l.pour_completed_at,l.arrived_at,l.dispatched_at)
                   > NOW()-INTERVAL '24 hours')",
    )
    .bind(load_id)
    .fetch_optional(&state.db)
    .await?;
    let trip = data.ok_or_else(|| AppError::NotFound("Trip link invalid or expired".into()))?;
    Ok(Json(json!({"success": true, "trip": trip})))
}

pub async fn load_status(
    State(state): State<AppState>,
    user: AuthUser,
    Path(load_id): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    authorize_load_share(&state, &user, load_id).await?;
    let status: Option<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('status',e.status,'attempts',e.attempts,
             'last_error',e.last_error,'updated_at',e.updated_at,
             'consent_recorded',COALESCE(c.opted_in,FALSE))
         FROM dispatch_whatsapp_events e
         LEFT JOIN dispatch_whatsapp_contacts c ON c.order_id=e.order_id
         WHERE e.load_id=$1",
    )
    .bind(load_id)
    .fetch_optional(&state.db)
    .await?;
    Ok(Json(json!({"notification": status})))
}

/// Meta GET challenge for WABA webhook verification.
pub async fn verify_meta_webhook(
    Query(query): Query<HashMap<String, String>>,
) -> Result<impl IntoResponse, AppError> {
    let expected = std::env::var("META_WEBHOOK_VERIFY_TOKEN")
        .map_err(|_| AppError::Unauthorized("Webhook verification unavailable".into()))?;
    if expected.len() < 32
        || query.get("hub.mode").map(String::as_str) != Some("subscribe")
        || !query
            .get("hub.verify_token")
            .is_some_and(|token| shared_secret_matches(token, &expected))
    {
        return Err(AppError::Unauthorized(
            "Invalid Meta webhook challenge".into(),
        ));
    }
    let challenge = query
        .get("hub.challenge")
        .filter(|s| s.len() <= 256)
        .cloned()
        .unwrap_or_default();
    Ok((StatusCode::OK, challenge))
}

// Opt-out commands are intentionally narrow. A casual mention of "stop"
// must not revoke consent; punctuation and casing do not affect explicit STOP.
fn extract_inbound_command_text(inbound: &Value) -> &str {
    inbound["text"]["body"]
        .as_str()
        .or_else(|| inbound["button"]["text"].as_str())
        .or_else(|| inbound["button"]["payload"].as_str())
        .or_else(|| inbound["interactive"]["button_reply"]["title"].as_str())
        .or_else(|| inbound["interactive"]["button_reply"]["id"].as_str())
        .or_else(|| inbound["interactive"]["list_reply"]["title"].as_str())
        .unwrap_or("")
}

fn is_marketing_stop(raw: &str) -> bool {
    let cleaned = raw
        .trim()
        .trim_end_matches(['.', '!', '?'])
        .trim()
        .to_ascii_uppercase();
    matches!(
        cleaned.as_str(),
        "STOP" | "STOP ALL" | "UNSUBSCRIBE" | "OPT OUT" | "STOP PROMOTIONS"
    )
}

// Store the provider message ID and apply its effects in the same transaction.
// A retried delivery after an error can reattempt both, while a completed
// delivery cannot reapply STOP to a later consent decision.
async fn process_verified_inbound(
    state: &AppState,
    sender_id: &str,
    inbound: &Value,
) -> Result<(), AppError> {
    let mut tx = state.db.begin().await?;
    if !crate::routes::admin_whatsapp::ingest_verified_message(state, &mut tx, sender_id, inbound)
        .await?
    {
        return Ok(());
    }
    let text = extract_inbound_command_text(inbound);
    let phone = inbound["from"]
        .as_str()
        .filter(|_| is_marketing_stop(text))
        // Ingestion already validated the provider's international digits.
        // A ten-digit sender ID can include the country code.
        .map(|from| format!("+{from}"));
    if let Some(phone) = phone {
        let stop_all = text
            .trim()
            .trim_end_matches(['.', '!', '?'])
            .trim()
            .eq_ignore_ascii_case("STOP ALL");
        // Durable global suppression prevents later orders,
        // another plant, or the CRM from resending to STOP.
        sqlx::query(
            "INSERT INTO whatsapp_marketing_opt_outs
             (phone_e164,source) VALUES($1,'whatsapp_stop')
             ON CONFLICT(phone_e164) DO UPDATE
             SET opted_out_at=NOW(),source='whatsapp_stop',
                 updated_at=NOW()",
        )
        .bind(&phone)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE dispatch_whatsapp_marketing_events SET
                status='cancelled',last_error='recipient_opted_out',
                updated_at=NOW()
             WHERE order_id IN (
                 SELECT order_id FROM dispatch_whatsapp_contacts
                 WHERE phone_e164=$1
             ) AND status IN (
                 'waiting_dispatch','needs_consent','pending'
             )",
        )
        .bind(&phone)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE dispatch_whatsapp_contacts
             SET marketing_opted_in=FALSE,
                 marketing_consent_recorded_at=NULL,updated_at=NOW()
             WHERE phone_e164=$1",
        )
        .bind(&phone)
        .execute(&mut *tx)
        .await?;
        if stop_all {
            sqlx::query(
                "UPDATE dispatch_whatsapp_events
                 SET status='cancelled',
                     last_error='recipient_opted_out_all',
                     updated_at=NOW()
                 WHERE order_id IN (
                   SELECT order_id FROM dispatch_whatsapp_contacts
                   WHERE phone_e164=$1
                 ) AND status IN ('waiting_dispatch','needs_consent','pending')",
            )
            .bind(&phone)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "UPDATE dispatch_whatsapp_contacts
                 SET opted_in=FALSE,updated_at=NOW()
                 WHERE phone_e164=$1",
            )
            .bind(&phone)
            .execute(&mut *tx)
            .await?;
        }
        // STOP also revokes the central CRM marketing consent,
        // regardless of which source originally recorded it.
        sqlx::query(
            "UPDATE admin_marketing_contacts SET
                 consent_status='OPTED_OUT',
                 consent_evidence='WhatsApp STOP request',
                 consent_recorded_at=NULL, updated_at=NOW()
             WHERE phone_e164=$1",
        )
        .bind(&phone)
        .execute(&mut *tx)
        .await?;
        // No queued central CRM message may outlive a
        // customer STOP event. In-flight provider sends are
        // marked uncertain and require independent review.
        sqlx::query(
            "UPDATE admin_marketing_deliveries SET
              status='cancelled',updated_at=NOW()
             WHERE contact_id IN (
               SELECT id FROM admin_marketing_contacts
               WHERE phone_e164=$1
             ) AND status='pending'",
        )
        .bind(&phone)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn fanout_provider_status(state: &AppState, sender_id: &str, id: &str, status: &str) {
    // Only the primary sender can produce operational Utility/owner events.
    if state.config.meta_whatsapp_phone_number_id.as_deref() == Some(sender_id) {
        if let Err(err) = dispatch_whatsapp::mark_provider_status(state, id, status).await {
            tracing::warn!(error = ?err, "dispatch_whatsapp status update failed");
        }
        if let Err(err) =
            crate::services::plant_owner_alert::mark_provider_status(state, id, status).await
        {
            tracing::warn!(error = ?err, "plant_owner_alert status update failed");
        }
    }
    if let Err(err) =
        crate::services::dispatch_marketing::mark_provider_status(state, id, status, sender_id)
            .await
    {
        tracing::warn!(error = ?err, "dispatch_marketing status update failed");
    }
    if let Err(err) =
        crate::routes::admin_whatsapp::mark_verified_status(state, id, status, sender_id).await
    {
        tracing::warn!(error = ?err, "admin_whatsapp status update failed");
    }
    if let Err(err) =
        crate::routes::admin_campaign::mark_provider_status(state, id, status, sender_id).await
    {
        tracing::warn!(error = ?err, "admin_campaign status update failed");
    }
}

/// Verify Meta's signed payload; never trust a provider status from an open endpoint.
pub async fn receive_meta_webhook(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<impl IntoResponse, AppError> {
    let secret = std::env::var("META_APP_SECRET")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| AppError::Unauthorized("Provider signature unavailable".into()))?;
    let supplied = headers
        .get("x-hub-signature-256")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("sha256="))
        .ok_or_else(|| AppError::Unauthorized("Missing Meta signature".into()))?;
    let signature = hex::decode(supplied)
        .map_err(|_| AppError::Unauthorized("Invalid Meta signature".into()))?;
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes())
        .map_err(|_| AppError::Unauthorized("Invalid webhook configuration".into()))?;
    mac.update(&body);
    mac.verify_slice(&signature)
        .map_err(|_| AppError::Unauthorized("Invalid Meta signature".into()))?;
    if body.len() > 64 * 1024 {
        return Err(AppError::BadRequest("Webhook payload is too large".into()));
    }
    let data: Value = serde_json::from_slice(&body)
        .map_err(|_| AppError::BadRequest("Invalid webhook body".into()))?;
    if data["object"] != "whatsapp_business_account" {
        return Ok(StatusCode::OK);
    }
    for entry in data["entry"].as_array().into_iter().flatten() {
        let Some(waba_id) = entry["id"].as_str() else {
            continue;
        };
        for change in entry["changes"].as_array().into_iter().flatten() {
            if change["field"] != "messages" {
                continue;
            }
            // Ignore status and inbound events for any unrelated sending number.
            let Some(sender_id) = change["value"]["metadata"]["phone_number_id"].as_str() else {
                continue;
            };
            if !state
                .config
                .matches_meta_sender(waba_id, sender_id)
                .map_err(AppError::Forbidden)?
            {
                continue;
            }
            for inbound in change["value"]["messages"].as_array().into_iter().flatten() {
                process_verified_inbound(&state, sender_id, inbound).await?;
            }
            for notification in change["value"]["statuses"].as_array().into_iter().flatten() {
                if let (Some(id), Some(status)) =
                    (notification["id"].as_str(), notification["status"].as_str())
                {
                    fanout_provider_status(&state, sender_id, id, status).await;
                    if state.config.meta_whatsapp_phone_number_id.as_deref() == Some(sender_id) {
                        crate::services::central_operational_alerts::mark_provider_status(
                            &state,
                            id,
                            status,
                            notification["biz_opaque_callback_data"].as_str(),
                        )
                        .await?;
                        crate::services::plant_owner_welcome::mark_whatsapp_status(
                            &state,
                            id,
                            status,
                            notification["biz_opaque_callback_data"].as_str(),
                        )
                        .await?;
                    }
                }
            }
        }
    }
    Ok(StatusCode::OK)
}

#[cfg(test)]
mod marketing_stop_tests {
    use super::is_marketing_stop;

    use crate::{config::AppConfig, state::AppState};
    use sqlx::PgPool;

    fn state(db: PgPool) -> AppState {
        AppState::new(
            db,
            AppConfig {
                database_url: String::new(),
                jwt_secret: "isolated-auth-test".repeat(8),
                jwt_expiration_hours: 1,
                port: 8000,
                host: "127.0.0.1".into(),
                cors_allowed_origins: vec![],
                environment: "test".into(),
                meta_whatsapp_token: None,
                meta_whatsapp_phone_number_id: Some("12345".into()),
                meta_whatsapp_waba_id: None,
                meta_graph_api_version: "v26.0".into(),
                email_api_key: None,
                email_from_address: "test@example.invalid".into(),
                otp_pepper: "isolated-auth-test".repeat(5),
                totp_keyring: crate::auth::totp_storage::TotpKeyring::for_test_fixtures(),
                otp_expiration_minutes: 5,
                otp_cooldown_seconds: 0,
                otp_max_verification_attempts: 3,
                play_signing_sha256: None,
                play_review_access_code: None,
                google_places_api_key: None,
            },
        )
    }

    #[sqlx::test]
    async fn verified_stop_preserves_ten_digit_international_sender(db: PgPool) {
        let state = state(db.clone());
        let message = serde_json::json!({
            "id": "wamid.international-stop",
            "from": "4523456789",
            "type": "text",
            "text": {"body": "STOP"}
        });
        super::process_verified_inbound(&state, "12345", &message)
            .await
            .unwrap();
        let suppressed: Vec<String> = sqlx::query_scalar(
            "SELECT phone_e164 FROM whatsapp_marketing_opt_outs
             WHERE phone_e164 IN ('+4523456789', '+914523456789')",
        )
        .fetch_all(&db)
        .await
        .unwrap();
        assert_eq!(suppressed, vec!["+4523456789"]);
    }

    #[sqlx::test]
    async fn verified_stop_is_atomic_and_provider_retries_are_idempotent(db: PgPool) {
        let state = state(db.clone());
        let phone = "+12025550101";
        let message_id = "wamid.synthetic-stop";
        let message = serde_json::json!({
            "id": message_id,
            "from": "12025550101",
            "type": "text",
            "text": {"body": "STOP"}
        });
        sqlx::query(
            "ALTER TABLE whatsapp_marketing_opt_outs ADD CONSTRAINT test_reject_stop CHECK (false)",
        )
        .execute(&db)
        .await
        .unwrap();
        assert!(super::process_verified_inbound(&state, "12345", &message)
            .await
            .is_err());
        let inbox_count = || async {
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM admin_whatsapp_messages WHERE provider_message_id=$1",
            )
            .bind(message_id)
            .fetch_one(&db)
            .await
            .unwrap()
        };
        assert_eq!(inbox_count().await, 0);
        sqlx::query("ALTER TABLE whatsapp_marketing_opt_outs DROP CONSTRAINT test_reject_stop")
            .execute(&db)
            .await
            .unwrap();

        super::process_verified_inbound(&state, "12345", &message)
            .await
            .unwrap();
        assert_eq!(inbox_count().await, 1);
        let count = || async {
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM whatsapp_marketing_opt_outs WHERE phone_e164=$1",
            )
            .bind(phone)
            .fetch_one(&db)
            .await
            .unwrap()
        };
        assert_eq!(count().await, 1);

        // Simulate a later explicit re-consent and a provider retry of the old event.
        sqlx::query("DELETE FROM whatsapp_marketing_opt_outs WHERE phone_e164=$1")
            .bind(phone)
            .execute(&db)
            .await
            .unwrap();
        super::process_verified_inbound(&state, "12345", &message)
            .await
            .unwrap();
        assert_eq!(count().await, 0);
        assert_eq!(inbox_count().await, 1);
    }

    #[test]
    fn unambiguous_stop_commands_revoke_marketing() {
        for yes in [
            "STOP",
            "Stop!",
            "stop",
            " stop ",
            "UNSUBSCRIBE",
            "OPT OUT",
            "STOP ALL",
            "stop promotions",
        ] {
            assert!(is_marketing_stop(yes), "{yes}");
        }
        for no in [
            "",
            "STOPPER",
            "please stop by the office",
            "STOP LOSS",
            "START",
        ] {
            assert!(!is_marketing_stop(no), "{no}");
        }
    }

    #[test]
    fn routine_customer_delivery_request_cannot_mark_marketing_reconsent() {
        let plain = serde_json::json!({"opted_in":true,"marketing_opted_in":true});
        let input: super::CustomerConsentInput = serde_json::from_value(plain).unwrap();
        assert!(!input.marketing_consent_action);
        let positive = serde_json::json!({
            "opted_in":true,
            "marketing_opted_in":true,
            "marketing_consent_action":true
        });
        let input: super::CustomerConsentInput = serde_json::from_value(positive).unwrap();
        assert!(input.marketing_consent_action);
    }

    #[test]
    fn quick_reply_and_interactive_stop_buttons_trigger_opt_out() {
        let button_payload = serde_json::json!({
            "type": "button",
            "button": {"text": "Stop Promotions", "payload": "STOP_PROMOTIONS"}
        });
        assert!(is_marketing_stop(super::extract_inbound_command_text(
            &button_payload
        )));
        let interactive_payload = serde_json::json!({
            "type": "interactive",
            "interactive": {"button_reply": {"id": "opt_out", "title": "STOP"}}
        });
        assert!(is_marketing_stop(super::extract_inbound_command_text(
            &interactive_payload
        )));
    }
}
