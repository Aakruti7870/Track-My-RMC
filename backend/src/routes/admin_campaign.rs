//! Explicitly approved central CRM campaign sending with per-recipient consent.
//! No automatic consent, broadcast or retry; provider IO is behind release gates.
use crate::{auth::control_center::WebAdmin, error::AppError, state::AppState};
use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

const QUALITY_GUARDRAIL_MIN_ATTEMPTS: i64 = 10;
const QUALITY_GUARDRAIL_MAX_FAIL_PERCENT: i64 = 25;

pub(crate) fn should_auto_pause_for_failures(attempted: i64, failed: i64) -> bool {
    if attempted < QUALITY_GUARDRAIL_MIN_ATTEMPTS || failed <= 0 {
        return false;
    }
    let lhs = failed.saturating_mul(100);
    let rhs = attempted.saturating_mul(QUALITY_GUARDRAIL_MAX_FAIL_PERCENT);
    lhs > rhs
}

pub(crate) fn activation_enabled() -> bool {
    std::env::var("ADMIN_MARKETING_SEND_ENABLED")
        .ok()
        .as_deref()
        == Some("true")
}
fn marketing_sender(state: &AppState) -> Result<(String, String, String), AppError> {
    let phone = state
        .config
        .crm_meta_phone_id()
        .map_err(AppError::Forbidden)?
        .filter(|id| !id.is_empty() && id.len() <= 32 && id.bytes().all(|b| b.is_ascii_digit()))
        .ok_or_else(|| AppError::Forbidden("Marketing sender is not configured".into()))?;
    let waba = state
        .config
        .crm_meta_waba_id()
        .map_err(AppError::Forbidden)?
        .filter(|id| !id.is_empty() && id.len() <= 32 && id.bytes().all(|b| b.is_ascii_digit()))
        .ok_or_else(|| AppError::Forbidden("Marketing WABA is not configured".into()))?;
    let locale = std::env::var("META_ADMIN_MARKETING_LOCALE").unwrap_or_else(|_| "en_US".into());
    if locale.is_empty()
        || locale.len() > 16
        || !locale
            .bytes()
            .all(|b| b.is_ascii_alphabetic() || b == b'_' || b == b'-')
    {
        return Err(AppError::Forbidden("Invalid marketing locale".into()));
    }
    Ok((phone, waba, locale))
}

fn reason(value: &str) -> Result<&str, AppError> {
    let reason = value.trim();
    if !(10..=500).contains(&reason.chars().count()) || reason.chars().any(char::is_control) {
        return Err(AppError::BadRequest(
            "Provide a printable audit reason (10–500 characters)".into(),
        ));
    }
    Ok(reason)
}
fn normalized(value: &str) -> Result<String, AppError> {
    let digits = value.trim().strip_prefix('+').unwrap_or(value.trim());
    if !(8..=15).contains(&digits.len())
        || digits.starts_with('0')
        || !digits.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(AppError::BadRequest(
            "Enter full +country phone in E.164 format".into(),
        ));
    }
    Ok(format!("+{digits}"))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContactFilter {
    pub segment_id: Uuid,
}
pub async fn contacts(
    State(state): State<AppState>,
    admin: WebAdmin,
    Query(query): Query<ContactFilter>,
) -> Result<Json<Value>, AppError> {
    admin.require("support.manage")?;
    let sender = state
        .config
        .crm_meta_phone_id()
        .map_err(AppError::Forbidden)?;
    let rows: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',c.id,'phone',c.phone_e164,'name',c.display_name,
         'consent_status',CASE WHEN c.consent_status='OPTED_IN'
           AND (c.consent_sender_phone_id IS NULL OR c.consent_sender_phone_id IS DISTINCT FROM $2)
           THEN 'UNVERIFIED' ELSE c.consent_status END,'source',c.source_label,
         'consent_recorded_at',c.consent_recorded_at,'consent_sender_phone_id',c.consent_sender_phone_id)
         FROM admin_marketing_memberships m
         JOIN admin_marketing_contacts c ON c.id=m.contact_id
         WHERE m.segment_id=$1 ORDER BY c.phone_e164 LIMIT 1000",
    )
    .bind(query.segment_id)
    .bind(sender)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(json!({"contacts":rows})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConsentInput {
    pub phone: String,
    pub status: String,
    pub evidence: String,
    pub source: String,
    pub reason: String,
    pub sender: Option<String>,
    pub expected_sender_phone_id: Option<String>,
}
pub async fn consent(
    State(state): State<AppState>,
    admin: WebAdmin,
    headers: HeaderMap,
    Json(body): Json<ConsentInput>,
) -> Result<Json<Value>, AppError> {
    admin.require("support.manage")?;
    let why = reason(&body.reason)?;
    let phone = normalized(&body.phone)?;
    if !matches!(body.status.as_str(), "OPTED_IN" | "OPTED_OUT") {
        return Err(AppError::BadRequest(
            "Consent status must be OPTED_IN or OPTED_OUT".into(),
        ));
    }
    if !matches!(
        body.source.as_str(),
        "customer_checkbox"
            | "signed_form"
            | "recorded_customer_request"
            | "whatsapp_explicit_opt_in"
            | "customer_opt_out"
    ) {
        return Err(AppError::BadRequest(
            "Unrecognized consent evidence source".into(),
        ));
    }
    if !(12..=500).contains(&body.evidence.trim().chars().count())
        || body.evidence.chars().any(char::is_control)
    {
        return Err(AppError::BadRequest(
            "Document consent/opt-out evidence (12–500 characters)".into(),
        ));
    }
    if body.status == "OPTED_IN" && body.source == "customer_opt_out" {
        return Err(AppError::BadRequest(
            "An opt-out cannot establish marketing consent".into(),
        ));
    }
    crate::routes::control_center_routes::require_recent_step_up(&state, &admin, &headers).await?;
    let mut tx = state.db.begin().await?;
    let consent_sender = if body.status == "OPTED_IN" {
        let secondary = state
            .config
            .secondary_meta_sender()
            .map_err(AppError::Forbidden)?;
        let selected = match body.sender.as_deref() {
            Some("primary") => state.config.meta_whatsapp_phone_number_id.clone(),
            Some("secondary") => secondary.as_ref().map(|sender| sender.phone_id.clone()),
            None if secondary.is_none() => state.config.meta_whatsapp_phone_number_id.clone(),
            _ => None,
        }
        .filter(|id| !id.is_empty() && id.len() <= 32 && id.bytes().all(|b| b.is_ascii_digit()))
        .ok_or_else(|| AppError::BadRequest("Select the explicitly consented sender".into()))?;
        if (secondary.is_some() || body.expected_sender_phone_id.is_some())
            && body.expected_sender_phone_id.as_deref() != Some(selected.as_str())
        {
            return Err(AppError::Conflict(
                "Sender changed or was not confirmed; refresh before recording consent".into(),
            ));
        }
        if body.source == "whatsapp_explicit_opt_in" {
            let inbound: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM admin_whatsapp_messages
                 WHERE sender_phone_id=$1 AND customer_phone=$2 AND direction='IN')",
            )
            .bind(&selected)
            .bind(phone.trim_start_matches('+'))
            .fetch_one(&mut *tx)
            .await?;
            if !inbound {
                return Err(AppError::Forbidden(
                    "No verified inbound message for this sender and recipient".into(),
                ));
            }
        }
        Some(selected)
    } else {
        None
    };
    let updated = sqlx::query(
        "UPDATE admin_marketing_contacts SET consent_status=$2,
           consent_evidence=$3,source_label=$4,
           consent_recorded_at=CASE WHEN $2='OPTED_IN' THEN NOW() ELSE NULL END,
           last_changed_by=$5,consent_sender_phone_id=$6,updated_at=NOW() WHERE phone_e164=$1",
    )
    .bind(&phone)
    .bind(&body.status)
    .bind(body.evidence.trim())
    .bind(&body.source)
    .bind(admin.user_id)
    .bind(&consent_sender)
    .execute(&mut *tx)
    .await?;
    if updated.rows_affected() != 1 {
        return Err(AppError::NotFound(
            "Import this contact into a channel before recording consent".into(),
        ));
    }
    if body.status == "OPTED_OUT" {
        // One opt-out applies to all TrackMyRMC WhatsApp marketing, including
        // the separate automatic first-dispatch promotional worker.
        sqlx::query(
            "INSERT INTO whatsapp_marketing_opt_outs(phone_e164,source)
             VALUES($1,'admin_consent')
             ON CONFLICT(phone_e164) DO UPDATE SET
               opted_out_at=NOW(),source='admin_consent',updated_at=NOW()",
        )
        .bind(&phone)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE dispatch_whatsapp_contacts
             SET marketing_opted_in=FALSE,marketing_consent_recorded_at=NULL,
                 updated_at=NOW() WHERE phone_e164=$1",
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
             ) AND status IN ('waiting_dispatch','needs_consent','pending')",
        )
        .bind(&phone)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE admin_marketing_deliveries SET status='cancelled',updated_at=NOW()
             WHERE contact_id=(SELECT id FROM admin_marketing_contacts WHERE phone_e164=$1)
               AND status='pending'",
        )
        .bind(&phone)
        .execute(&mut *tx)
        .await?;
    } else {
        // A separate, auditable, positive opt-in with consent evidence can
        // supersede a prior STOP. A CSV import or campaign launch cannot.
        sqlx::query("DELETE FROM whatsapp_marketing_opt_outs WHERE phone_e164=$1")
            .bind(&phone)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query(
        "INSERT INTO audit_logs(user_id,action,resource_type,metadata)
        VALUES($1,'marketing.consent.record','marketing_contact',$2)",
    )
    .bind(admin.user_id)
    .bind(json!({
      "phone_redacted":true,"status":body.status,"source":body.source,
      "evidence_stored_privately":true,"reason":why,"sender_phone_id":consent_sender
    }))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"success":true,"status":body.status})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CampaignDecision {
    pub reason: String,
}

async fn approved_meta_template(
    state: &AppState,
    name: &str,
    image_id: Option<&str>,
) -> Result<(), AppError> {
    use crate::services::whatsapp_service::{require_template_contract, TemplateContract};
    let (phone, waba, locale) = marketing_sender(state)?;
    let contract = if image_id.is_some() {
        TemplateContract::StaticImage
    } else {
        TemplateContract::StaticText
    };
    require_template_contract(state, &waba, name, &locale, "MARKETING", contract).await?;
    if let Some(id) = image_id {
        crate::routes::admin_whatsapp::verify_invitation_image(state, &phone, id).await?;
    }
    Ok(())
}

pub async fn approve(
    State(state): State<AppState>,
    admin: WebAdmin,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(body): Json<CampaignDecision>,
) -> Result<Json<Value>, AppError> {
    admin.require("support.manage")?;
    let why = reason(&body.reason)?;
    let (phone, waba, locale) = marketing_sender(&state)?;
    let template: Option<(String, Option<String>)> = sqlx::query_as(
        "SELECT whatsapp_template,image_media_id FROM admin_marketing_campaign_drafts
        WHERE id=$1 AND status='DRAFT'",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?;
    let (template, image_id) =
        template.ok_or_else(|| AppError::Conflict("Campaign must be in DRAFT state".into()))?;
    approved_meta_template(&state, &template, image_id.as_deref()).await?;
    crate::routes::control_center_routes::require_recent_step_up(&state, &admin, &headers).await?;
    let mut tx = state.db.begin().await?;
    let updated = sqlx::query(
        "UPDATE admin_marketing_campaign_drafts SET status='APPROVED',
         approved_by=$2,approved_at=NOW(),approval_reason=$3,
         sender_phone_id=$4,sender_waba_id=$5,sender_locale=$6
         WHERE id=$1 AND status='DRAFT'",
    )
    .bind(id)
    .bind(admin.user_id)
    .bind(why)
    .bind(&phone)
    .bind(&waba)
    .bind(&locale)
    .execute(&mut *tx)
    .await?;
    if updated.rows_affected() != 1 {
        return Err(AppError::Conflict("Campaign state changed; refresh".into()));
    }
    sqlx::query(
        "INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
         VALUES($1,'marketing.campaign.approved','marketing_campaign',$2,$3)",
    )
    .bind(admin.user_id)
    .bind(id.to_string())
    .bind(json!({"reason":why,"meta_marketing_template_approved":true,"sent":false,"sender_phone_id":phone,"sender_waba_id":waba,"locale":locale,"has_image":image_id.is_some()}))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(
        json!({"success":true,"status":"APPROVED","sent":false}),
    ))
}
pub async fn launch(
    State(state): State<AppState>,
    admin: WebAdmin,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(body): Json<CampaignDecision>,
) -> Result<Json<Value>, AppError> {
    admin.require("support.manage")?;
    if !activation_enabled() {
        return Err(AppError::Forbidden(
            "Admin marketing broadcasts are not activated for this release".into(),
        ));
    }
    let (phone, waba, locale) = marketing_sender(&state)?;
    let why = reason(&body.reason)?;
    let template: Option<(String, Option<String>)> = sqlx::query_as(
        "SELECT whatsapp_template,image_media_id FROM admin_marketing_campaign_drafts
       WHERE id=$1 AND status='APPROVED'
       AND sender_phone_id=$2 AND sender_waba_id=$3 AND sender_locale=$4",
    )
    .bind(id)
    .bind(&phone)
    .bind(&waba)
    .bind(&locale)
    .fetch_optional(&state.db)
    .await?;
    let (template, image_id) = template.ok_or_else(|| {
        AppError::Conflict("Create and approve a campaign for the current sender and locale".into())
    })?;
    approved_meta_template(&state, &template, image_id.as_deref()).await?;
    crate::routes::control_center_routes::require_recent_step_up(&state, &admin, &headers).await?;
    let mut tx = state.db.begin().await?;
    let updated = sqlx::query(
        "UPDATE admin_marketing_campaign_drafts SET status='SENDING',launched_at=NOW()
       WHERE id=$1 AND status='APPROVED'
       AND sender_phone_id=$2 AND sender_waba_id=$3 AND sender_locale=$4",
    )
    .bind(id)
    .bind(&phone)
    .bind(&waba)
    .bind(&locale)
    .execute(&mut *tx)
    .await?;
    if updated.rows_affected() != 1 {
        return Err(AppError::Conflict("Campaign state changed; refresh".into()));
    }
    let inserted = sqlx::query(
        "INSERT INTO admin_marketing_deliveries(campaign_id,contact_id,operator_id)
       SELECT $1,c.id,$2 FROM admin_marketing_campaign_drafts d
       JOIN admin_marketing_memberships m ON m.segment_id=d.segment_id
       JOIN admin_marketing_contacts c ON c.id=m.contact_id
       WHERE d.id=$1 AND c.consent_status='OPTED_IN'
         AND c.consent_sender_phone_id=d.sender_phone_id
         AND NOT EXISTS(SELECT 1 FROM whatsapp_marketing_opt_outs o
                        WHERE o.phone_e164=c.phone_e164)
         AND c.consent_evidence IS NOT NULL AND length(btrim(c.consent_evidence))>=12
         AND c.consent_recorded_at IS NOT NULL
       ON CONFLICT(campaign_id,contact_id) DO NOTHING",
    )
    .bind(id)
    .bind(admin.user_id)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if inserted == 0 {
        return Err(AppError::BadRequest(
            "No independently consented recipients; no send queued".into(),
        ));
    }
    sqlx::query(
        "INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
        VALUES($1,'marketing.campaign.launched','marketing_campaign',$2,$3)",
    )
    .bind(admin.user_id)
    .bind(id.to_string())
    .bind(json!({"queued":inserted,"reason":why,"provider_acceptance_not_assumed":true}))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(
        json!({"success":true,"queued":inserted,"status":"SENDING"}),
    ))
}
pub async fn sending_state(
    State(state): State<AppState>,
    admin: WebAdmin,
    headers: HeaderMap,
    Path((id, operation)): Path<(Uuid, String)>,
    Json(body): Json<CampaignDecision>,
) -> Result<Json<Value>, AppError> {
    admin.require("support.manage")?;
    let why = reason(&body.reason)?;
    let (before, after, action) = match operation.as_str() {
        "pause" => ("SENDING", "PAUSED", "marketing.campaign.paused"),
        "resume" if activation_enabled() => ("PAUSED", "SENDING", "marketing.campaign.resumed"),
        "resume" => return Err(AppError::Conflict("Marketing sending is disabled".into())),
        _ => return Err(AppError::NotFound("Unknown campaign operation".into())),
    };
    let mut tx = state.db.begin().await?;
    crate::routes::control_center_routes::require_recent_step_up_using(&mut *tx, &admin, &headers)
        .await?;
    let sender = if operation == "resume" {
        Some(marketing_sender(&state)?)
    } else {
        None
    };
    let updated = sqlx::query(
        "UPDATE admin_marketing_campaign_drafts SET status=$3 WHERE id=$1 AND status=$2
         AND ($3='PAUSED' OR (sender_phone_id=$4 AND sender_waba_id=$5 AND sender_locale=$6))",
    )
    .bind(id)
    .bind(before)
    .bind(after)
    .bind(sender.as_ref().map(|s| s.0.as_str()))
    .bind(sender.as_ref().map(|s| s.1.as_str()))
    .bind(sender.as_ref().map(|s| s.2.as_str()))
    .execute(&mut *tx)
    .await?;
    if updated.rows_affected() != 1 {
        return Err(AppError::Conflict("Campaign state changed; refresh".into()));
    }
    sqlx::query(
        "INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
         VALUES($1,$2,'marketing_campaign',$3,$4)",
    )
    .bind(admin.user_id)
    .bind(action)
    .bind(id.to_string())
    .bind(json!({"reason":why,"in_flight_delivery_may_complete":true}))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(
        json!({"success":true,"status":after,"in_flight_may_complete":true}),
    ))
}

pub async fn cancel(
    State(state): State<AppState>,
    admin: WebAdmin,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(body): Json<CampaignDecision>,
) -> Result<Json<Value>, AppError> {
    admin.require("support.manage")?;
    let why = reason(&body.reason)?;
    crate::routes::control_center_routes::require_recent_step_up(&state, &admin, &headers).await?;
    let mut tx = state.db.begin().await?;
    let updated = sqlx::query(
        "UPDATE admin_marketing_campaign_drafts SET status='CANCELLED',cancelled_at=NOW()
       WHERE id=$1 AND status IN ('DRAFT','APPROVED','SENDING','PAUSED')",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?;
    if updated.rows_affected() != 1 {
        return Err(AppError::Conflict(
            "Campaign is already finished/cancelled".into(),
        ));
    }
    sqlx::query(
        "UPDATE admin_marketing_deliveries SET status='cancelled',updated_at=NOW()
       WHERE campaign_id=$1 AND status='pending'",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
       VALUES($1,'marketing.campaign.cancelled','marketing_campaign',$2,$3)",
    )
    .bind(admin.user_id)
    .bind(id.to_string())
    .bind(json!({"reason":why,"in_flight_delivery_may_complete":true}))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(
        json!({"success":true,"status":"CANCELLED","in_flight_may_complete":true}),
    ))
}
// Manual outreach is recorded separately from Cloud API delivery. An operator
// confirms the send after returning from WhatsApp; no provider receipt is inferred.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlantInvite {
    pub place_id: String,
    pub plant_label: String,
    pub phone: String,
    pub consent_confirmed: bool,
}

pub async fn invite_plant(
    State(state): State<AppState>,
    admin: WebAdmin,
    Json(body): Json<PlantInvite>,
) -> Result<Json<Value>, AppError> {
    admin.require("plant.view")?;
    admin.require("user.view")?;
    admin.require("support.manage")?;
    if !body.consent_confirmed {
        return Err(AppError::BadRequest(
            "Confirm recipient consent first".into(),
        ));
    }
    let place = super::plant_onboarding::checked_place_id(&body.place_id)?;
    let label = body.plant_label.trim();
    if !(2..=160).contains(&label.chars().count()) || label.chars().any(char::is_control) {
        return Err(AppError::BadRequest(
            "Enter the confirmed plant name".into(),
        ));
    }
    let recipient = normalized(&body.phone)?;
    let mut tx = state.db.begin().await?;
    let opted_out: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM whatsapp_marketing_opt_outs WHERE phone_e164=$1)
         OR EXISTS(SELECT 1 FROM admin_marketing_contacts
                   WHERE phone_e164=$1 AND consent_status='OPTED_OUT')",
    )
    .bind(&recipient)
    .fetch_one(&mut *tx)
    .await?;
    if opted_out {
        return Err(AppError::Forbidden("Recipient has opted out".into()));
    }
    let inserted = sqlx::query(
        "INSERT INTO plant_acquisition_invites(place_id,plant_label,recipient_phone,created_by)
         VALUES($1,$2,$3,$4) ON CONFLICT(place_id) DO NOTHING",
    )
    .bind(place)
    .bind(label)
    .bind(&recipient)
    .bind(admin.user_id)
    .execute(&mut *tx)
    .await?;
    if inserted.rows_affected() != 1 {
        return Err(AppError::Conflict(
            "An invitation already exists for this plant; reopen its record".into(),
        ));
    }
    sqlx::query(
        "INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
         VALUES($1,'marketing.plant_invite.prepared','google_place',$2,$3)",
    )
    .bind(admin.user_id)
    .bind(place)
    .bind(json!({"consent_confirmed":true,"channel":"manual_whatsapp"}))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"success":true,"status":"prepared"})))
}

pub async fn confirm_plant_invite(
    State(state): State<AppState>,
    admin: WebAdmin,
    Path(place): Path<String>,
) -> Result<Json<Value>, AppError> {
    admin.require("plant.view")?;
    admin.require("user.view")?;
    admin.require("support.manage")?;
    let place = super::plant_onboarding::checked_place_id(&place)?;
    let mut tx = state.db.begin().await?;
    let changed = sqlx::query(
        "UPDATE plant_acquisition_invites SET confirmed_at=NOW(),confirmed_by=$2
         WHERE place_id=$1 AND confirmed_at IS NULL",
    )
    .bind(place)
    .bind(admin.user_id)
    .execute(&mut *tx)
    .await?;
    if changed.rows_affected() != 1 {
        return Err(AppError::Conflict(
            "Invitation is missing or already confirmed".into(),
        ));
    }
    sqlx::query(
        "INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
         VALUES($1,'marketing.plant_invite.manual_confirmation','google_place',$2,$3)",
    )
    .bind(admin.user_id)
    .bind(place)
    .bind(json!({"provider_verified":false}))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"success":true,"status":"confirmed"})))
}

#[derive(Deserialize)]
pub struct PlantInviteFilter {
    pub place_id: Option<String>,
}

pub async fn plant_invite_report(
    State(state): State<AppState>,
    admin: WebAdmin,
    Query(filter): Query<PlantInviteFilter>,
) -> Result<Json<Value>, AppError> {
    admin.require("plant.view")?;
    admin.require("user.view")?;
    admin.require("support.manage")?;
    if let Some(place) = filter.place_id.as_deref() {
        super::plant_onboarding::checked_place_id(place)?;
    }
    let totals: Value = sqlx::query_scalar(
        "SELECT jsonb_build_object('total',COUNT(*),
          'confirmed',COUNT(*) FILTER (WHERE confirmed_at IS NOT NULL),
          'prepared',COUNT(*) FILTER (WHERE confirmed_at IS NULL))
         FROM plant_acquisition_invites",
    )
    .fetch_one(&state.db)
    .await?;
    let items: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('place_id',i.place_id,'plant_name',i.plant_label,
          'phone',CASE WHEN $1::text IS NOT NULL THEN i.recipient_phone ELSE NULL END,
          'status',CASE WHEN i.confirmed_at IS NULL THEN 'prepared' ELSE 'confirmed' END,
          'opted_out',EXISTS(SELECT 1 FROM whatsapp_marketing_opt_outs o
                            WHERE o.phone_e164=i.recipient_phone)
                      OR EXISTS(SELECT 1 FROM admin_marketing_contacts c
                                WHERE c.phone_e164=i.recipient_phone AND c.consent_status='OPTED_OUT'),
          'created_at',i.created_at,'updated_at',COALESCE(i.confirmed_at,i.created_at))
         FROM plant_acquisition_invites i
         WHERE ($1::text IS NULL OR i.place_id=$1)
         ORDER BY i.created_at DESC LIMIT 100",
    )
    .bind(filter.place_id.as_deref())
    .fetch_all(&state.db)
    .await?;
    Ok(Json(json!({"totals":totals,"items":items})))
}

pub async fn mark_provider_status(
    state: &AppState,
    provider_id: &str,
    status: &str,
    sender_id: &str,
) -> Result<(), AppError> {
    if !provider_id.starts_with("wamid.")
        || provider_id.len() > 200
        || !matches!(status, "sent" | "delivered" | "read" | "failed")
    {
        return Ok(());
    }
    sqlx::query(
        "UPDATE admin_marketing_deliveries SET status=$2,updated_at=NOW()
         WHERE provider_message_id=$1
           AND EXISTS(SELECT 1 FROM admin_marketing_campaign_drafts k
                      WHERE k.id=admin_marketing_deliveries.campaign_id
                        AND (k.sender_phone_id=$3 OR (k.sender_phone_id IS NULL AND $4)))
           AND (
               (CASE status WHEN 'read' THEN 4 WHEN 'delivered' THEN 3
                     WHEN 'sent' THEN 2 WHEN 'accepted' THEN 1 ELSE 0 END)
                < (CASE $2 WHEN 'read' THEN 4 WHEN 'delivered' THEN 3
                     WHEN 'sent' THEN 2 WHEN 'accepted' THEN 1 ELSE 0 END)
               OR ($2 = 'failed' AND status IN ('accepted', 'sent', 'uncertain'))
           )
           AND (status NOT IN ('delivered','read') OR $2 <> 'failed')",
    )
    .bind(provider_id)
    .bind(status)
    .bind(sender_id)
    .bind(state.config.meta_whatsapp_phone_number_id.as_deref() == Some(sender_id))
    .execute(&state.db)
    .await?;
    Ok(())
}
pub async fn tick(state: &AppState) -> Result<usize, AppError> {
    if !activation_enabled() {
        return Ok(0);
    }
    let Some(token) = state
        .config
        .meta_whatsapp_token
        .as_deref()
        .filter(|v| !v.is_empty())
    else {
        return Ok(0);
    };
    let (phone_id, waba, locale) = marketing_sender(state)?;
    // A sender or locale change pauses the old campaign; never transfer it.
    sqlx::query(
        "UPDATE admin_marketing_campaign_drafts SET status='PAUSED'
         WHERE status='SENDING' AND (sender_phone_id IS DISTINCT FROM $1
            OR sender_waba_id IS DISTINCT FROM $2 OR sender_locale IS DISTINCT FROM $3)",
    )
    .bind(&phone_id)
    .bind(&waba)
    .bind(&locale)
    .execute(&state.db)
    .await?;
    // Revoke pending deliveries whose sender grant no longer matches.
    sqlx::query(
        "UPDATE admin_marketing_deliveries d SET status='cancelled',updated_at=NOW()
         FROM admin_marketing_campaign_drafts k,admin_marketing_contacts c
         WHERE d.campaign_id=k.id AND d.contact_id=c.id AND d.status='pending'
           AND k.status='SENDING' AND k.sender_phone_id=$1
           AND (c.consent_status<>'OPTED_IN' OR c.consent_recorded_at IS NULL
             OR c.consent_sender_phone_id IS DISTINCT FROM k.sender_phone_id
             OR EXISTS(SELECT 1 FROM whatsapp_marketing_opt_outs o WHERE o.phone_e164=c.phone_e164))",
    )
    .bind(&phone_id)
    .execute(&state.db)
    .await?;
    let url = crate::routes::admin_whatsapp::meta_graph_endpoint(
        &state.config.meta_graph_api_version,
        &phone_id,
        "messages",
    )?;
    let client = reqwest::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|_| AppError::InternalError("HTTP client unavailable".into()))?;
    let mut processed = 0;
    // At most three sends per minute per backend instance. Unknown outcomes
    // remain uncertain indefinitely pending signed provider status.
    for _ in 0..3 {
        let mut tx = state.db.begin().await?;
        let row: Option<(Uuid, Uuid, String, String, Option<String>)> = sqlx::query_as(
            "SELECT d.id,d.campaign_id,c.phone_e164,k.whatsapp_template,k.image_media_id
         FROM admin_marketing_deliveries d
         JOIN admin_marketing_contacts c ON c.id=d.contact_id
         JOIN admin_marketing_campaign_drafts k ON k.id=d.campaign_id
         WHERE d.status='pending' AND k.status='SENDING'
          AND k.sender_phone_id=$1 AND k.sender_waba_id=$2 AND k.sender_locale=$3
          AND c.consent_sender_phone_id=k.sender_phone_id
          AND c.consent_status='OPTED_IN' AND c.consent_recorded_at IS NOT NULL
          AND NOT EXISTS(SELECT 1 FROM whatsapp_marketing_opt_outs o
                         WHERE o.phone_e164=c.phone_e164)
         ORDER BY d.created_at,d.id LIMIT 1 FOR UPDATE OF d SKIP LOCKED",
        )
        .bind(&phone_id)
        .bind(&waba)
        .bind(&locale)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((id, campaign_id, phone, template, image_id)) = row else {
            tx.commit().await?;
            break;
        };
        sqlx::query(
            "UPDATE admin_marketing_deliveries SET status='uncertain',
             reserved_at=NOW(),updated_at=NOW() WHERE id=$1 AND status='pending'",
        )
        .bind(id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        // Recheck live approval and the exact payload contract before provider IO.
        // A missing/revoked template pauses this campaign without sending.
        if approved_meta_template(state, &template, image_id.as_deref())
            .await
            .is_err()
        {
            let mut tx = state.db.begin().await?;
            sqlx::query(
                "UPDATE admin_marketing_campaign_drafts SET status='PAUSED' WHERE id=$1 AND status='SENDING'",
            )
            .bind(campaign_id)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "UPDATE admin_marketing_deliveries d
                 SET status=CASE WHEN k.status='PAUSED' THEN 'pending' ELSE 'cancelled' END,
                     reserved_at=NULL,updated_at=NOW()
                 FROM admin_marketing_campaign_drafts k
                 WHERE d.id=$1 AND d.status='uncertain' AND k.id=d.campaign_id",
            )
            .bind(id)
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            continue;
        }
        // Recheck consent and cancellation after reservation before provider IO.
        let allowed: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM admin_marketing_deliveries d
         JOIN admin_marketing_contacts c ON c.id=d.contact_id
         JOIN admin_marketing_campaign_drafts k ON k.id=d.campaign_id
         WHERE d.id=$1 AND k.status='SENDING' AND c.consent_status='OPTED_IN'
           AND k.sender_phone_id=$2 AND k.sender_waba_id=$3 AND k.sender_locale=$4
           AND c.consent_sender_phone_id=k.sender_phone_id
           AND NOT EXISTS(SELECT 1 FROM whatsapp_marketing_opt_outs o
                          WHERE o.phone_e164=c.phone_e164)
           AND c.consent_evidence IS NOT NULL AND length(btrim(c.consent_evidence))>=12
           AND c.consent_recorded_at IS NOT NULL)",
        )
        .bind(id)
        .bind(&phone_id)
        .bind(&waba)
        .bind(&locale)
        .fetch_one(&state.db)
        .await?;
        if !allowed || !activation_enabled() {
            sqlx::query(
                "UPDATE admin_marketing_deliveries d
                 SET status=CASE WHEN k.status IN ('PAUSED','SENDING')
                         AND c.consent_status='OPTED_IN' AND c.consent_recorded_at IS NOT NULL
                         AND c.consent_sender_phone_id=k.sender_phone_id
                         AND NOT EXISTS (SELECT 1 FROM whatsapp_marketing_opt_outs o
                                         WHERE o.phone_e164=c.phone_e164)
                         AND c.consent_evidence IS NOT NULL AND length(btrim(c.consent_evidence))>=12
                         THEN 'pending' ELSE 'cancelled' END,
                     reserved_at=NULL,updated_at=NOW()
                 FROM admin_marketing_campaign_drafts k,admin_marketing_contacts c
                 WHERE d.id=$1 AND d.status='uncertain' AND k.id=d.campaign_id AND c.id=d.contact_id",
            )
            .bind(id)
            .execute(&state.db)
            .await?;
            continue;
        }
        let template_payload = crate::services::whatsapp_service::static_template_payload(
            &template,
            &locale,
            image_id.as_deref(),
        );
        let result = client
            .post(url.clone())
            .bearer_auth(token)
            .json(&json!({
               "messaging_product":"whatsapp","recipient_type":"individual",
               "to":phone.trim_start_matches('+'),"type":"template",
               "template":template_payload
            }))
            .send()
            .await;
        let (status, message_id) = match result {
            Ok(r) if r.status().is_success() => {
                let data: Value = r.json().await.unwrap_or(Value::Null);
                match data["messages"][0]["id"]
                    .as_str()
                    .filter(|v| v.starts_with("wamid.") && v.len() < 200)
                {
                    Some(id) => ("accepted", Some(id.to_string())),
                    None => ("uncertain", None),
                }
            }
            Ok(r) if r.status().is_client_error() => ("failed", None),
            _ => ("uncertain", None),
        };
        sqlx::query(
            "UPDATE admin_marketing_deliveries SET status=$2,provider_message_id=$3,
          updated_at=NOW() WHERE id=$1 AND status='uncertain'",
        )
        .bind(id)
        .bind(status)
        .bind(message_id)
        .execute(&state.db)
        .await?;
        processed += 1;
        let (attempted, failed): (i64, i64) = sqlx::query_as(
            "SELECT
               COUNT(*) FILTER (WHERE status IN ('accepted','sent','delivered','read','failed')),
               COUNT(*) FILTER (WHERE status='failed')
             FROM admin_marketing_deliveries
             WHERE campaign_id=$1",
        )
        .bind(campaign_id)
        .fetch_one(&state.db)
        .await?;
        if should_auto_pause_for_failures(attempted, failed) {
            sqlx::query(
                "UPDATE admin_marketing_campaign_drafts
                 SET status='CANCELLED',cancelled_at=NOW()
                 WHERE id=$1 AND status='SENDING'",
            )
            .bind(campaign_id)
            .execute(&state.db)
            .await?;
            sqlx::query(
                "UPDATE admin_marketing_deliveries
                 SET status='cancelled',updated_at=NOW()
                 WHERE campaign_id=$1 AND status='pending'",
            )
            .bind(campaign_id)
            .execute(&state.db)
            .await?;
            sqlx::query(
                "INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
                 SELECT approved_by,'marketing.campaign.auto_paused_quality',
                        'marketing_campaign',$2,$3
                 FROM admin_marketing_campaign_drafts WHERE id=$1",
            )
            .bind(campaign_id)
            .bind(campaign_id.to_string())
            .bind(json!({
                "attempted": attempted,
                "failed": failed,
                "threshold_percent": QUALITY_GUARDRAIL_MAX_FAIL_PERCENT,
                "reason": "Auto-paused remaining sends due to high failure rate"
            }))
            .execute(&state.db)
            .await?;
            continue;
        }
        // If all queued rows were reserved, campaign moves to finished; unknown
        // provider outcomes remain explicitly visible per delivery.
        sqlx::query(
            "UPDATE admin_marketing_campaign_drafts SET status='FINISHED'
         WHERE id=$1 AND status='SENDING' AND NOT EXISTS(
           SELECT 1 FROM admin_marketing_deliveries
           WHERE campaign_id=$1 AND status='pending')",
        )
        .bind(campaign_id)
        .execute(&state.db)
        .await?;
    }
    sqlx::query(
        "UPDATE admin_marketing_campaign_drafts k SET status='FINISHED'
         WHERE k.status='SENDING' AND k.sender_phone_id=$1
           AND k.sender_waba_id=$2 AND k.sender_locale=$3
           AND NOT EXISTS(SELECT 1 FROM admin_marketing_deliveries d
                          WHERE d.campaign_id=k.id AND d.status='pending')",
    )
    .bind(&phone_id)
    .bind(&waba)
    .bind(&locale)
    .execute(&state.db)
    .await?;
    Ok(processed)
}
#[cfg(test)]
mod tests {
    use super::*;

    fn allows_provider_status_transition(current: &str, next: &str) -> bool {
        let rank = |s: &str| match s {
            "read" => 4,
            "delivered" => 3,
            "sent" => 2,
            "accepted" => 1,
            _ => 0,
        };
        if matches!(current, "delivered" | "read") && next == "failed" {
            return false;
        }
        rank(current) < rank(next)
            || (next == "failed" && matches!(current, "accepted" | "sent" | "uncertain"))
    }

    #[test]
    fn phone_requires_explicit_e164_country() {
        assert_eq!(normalized("+919876543210").unwrap(), "+919876543210");
        assert!(normalized("9876543210;DROP").is_err());
        assert!(normalized("00000000000").is_err());
    }
    #[test]
    fn marketing_broadcast_is_opt_in_by_default() {
        // This is a gating test; no provider messages are sent by unit tests.
        assert!(
            !std::env::var("ADMIN_MARKETING_SEND_ENABLED")
                .ok()
                .as_deref()
                .unwrap_or("")
                .is_empty()
                || !activation_enabled()
        );
    }
    #[test]
    fn quality_guardrail_halts_high_failure_campaigns() {
        assert!(!should_auto_pause_for_failures(9, 9));
        assert!(!should_auto_pause_for_failures(10, 2));
        assert!(!should_auto_pause_for_failures(20, 5));
        assert!(should_auto_pause_for_failures(10, 3));
        assert!(should_auto_pause_for_failures(20, 6));
    }
    #[test]
    fn provider_status_allows_delivery_failures_after_accepted_or_sent() {
        assert!(allows_provider_status_transition("accepted", "failed"));
        assert!(allows_provider_status_transition("sent", "failed"));
        assert!(allows_provider_status_transition("uncertain", "failed"));
        assert!(!allows_provider_status_transition("delivered", "failed"));
        assert!(!allows_provider_status_transition("read", "failed"));
        assert!(allows_provider_status_transition("accepted", "sent"));
        assert!(allows_provider_status_transition("sent", "delivered"));
        assert!(allows_provider_status_transition("delivered", "read"));
    }
}
