//! Dedicated, privacy-restricted Meta WhatsApp customer inbox for Central Admin.
//! Inbound messages are stored only after the existing HMAC/WABA verification.
//! Free-form replies are manual, 24-hour-window only, and never blindly retried;
//! expired windows can be reopened via approved Meta Template Messages.
use crate::services::whatsapp_service::{
    require_template_contract, static_template_payload, supports_template_contract,
    TemplateContract,
};
use crate::{auth::control_center::WebAdmin, error::AppError, state::AppState};
use axum::{
    body::Body,
    extract::{Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;
use uuid::Uuid;

// The Meta transport must never resolve a caller-controlled URL or downgrade
// to cleartext. Path segments are validated before an HTTPS-only request.
pub(crate) fn meta_graph_endpoint(
    version: &str,
    id: &str,
    endpoint: &str,
) -> Result<reqwest::Url, AppError> {
    let numeric_version = version.strip_prefix('v').and_then(|v| v.split_once('.'));
    let version_ok = numeric_version.is_some_and(|(major, minor)| {
        !major.is_empty()
            && !minor.is_empty()
            && major.bytes().all(|c| c.is_ascii_digit())
            && minor.bytes().all(|c| c.is_ascii_digit())
    });
    if !version_ok
        || !(1..=32).contains(&id.len())
        || !id.bytes().all(|c| c.is_ascii_digit())
        || !matches!(endpoint, "messages" | "message_templates")
    {
        return Err(AppError::BadRequest(
            "Invalid Meta Graph endpoint configuration".into(),
        ));
    }
    let mut url = reqwest::Url::parse("https://graph.facebook.com/")
        .map_err(|_| AppError::InternalError("Meta Graph HTTPS endpoint unavailable".into()))?;
    {
        let mut segments = url
            .path_segments_mut()
            .map_err(|_| AppError::InternalError("Meta Graph path unavailable".into()))?;
        segments.push(version).push(id).push(endpoint);
    }
    Ok(url)
}

fn meta_media_lookup_url(version: &str, media_id: &str) -> Result<reqwest::Url, AppError> {
    let numeric_version = version.strip_prefix('v').and_then(|v| v.split_once('.'));
    let version_ok = numeric_version.is_some_and(|(major, minor)| {
        !major.is_empty()
            && !minor.is_empty()
            && major.bytes().all(|c| c.is_ascii_digit())
            && minor.bytes().all(|c| c.is_ascii_digit())
    });
    if !version_ok
        || !(1..=128).contains(&media_id.len())
        || !media_id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
    {
        return Err(AppError::BadRequest("Invalid Meta media identifier".into()));
    }
    let mut url = reqwest::Url::parse("https://graph.facebook.com/")
        .map_err(|_| AppError::InternalError("Meta Graph HTTPS endpoint unavailable".into()))?;
    {
        let mut segments = url
            .path_segments_mut()
            .map_err(|_| AppError::InternalError("Meta Graph path unavailable".into()))?;
        segments.push(version).push(media_id);
    }
    Ok(url)
}

pub(crate) async fn verify_invitation_image(
    state: &AppState,
    sender: &str,
    media_id: &str,
) -> Result<(), AppError> {
    if media_id.is_empty() || media_id.len() > 32 || !media_id.bytes().all(|b| b.is_ascii_digit()) {
        return Err(AppError::BadRequest(
            "Enter a Meta-uploaded image media ID".into(),
        ));
    }
    let url = meta_media_lookup_url(&state.config.meta_graph_api_version, media_id)?;
    let token = state
        .config
        .meta_whatsapp_token
        .as_deref()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AppError::Forbidden("Meta sender token unavailable".into()))?;
    let client = reqwest::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(12))
        .build()
        .map_err(|_| AppError::InternalError("HTTP client unavailable".into()))?;
    let response = client
        .get(url)
        .query(&[("phone_number_id", sender)])
        .bearer_auth(token)
        .send()
        .await
        .map_err(|_| AppError::Forbidden("Meta image verification unavailable".into()))?;
    if !response.status().is_success() {
        return Err(AppError::Forbidden(
            "Image is unavailable for the selected sender".into(),
        ));
    }
    let data: Value = response
        .json()
        .await
        .map_err(|_| AppError::Forbidden("Invalid Meta image metadata".into()))?;
    let size = data["file_size"]
        .as_u64()
        .or_else(|| data["file_size"].as_str()?.parse().ok());
    if data["id"].as_str() != Some(media_id)
        || !matches!(data["mime_type"].as_str(), Some("image/jpeg" | "image/png"))
        || size.is_none_or(|n| n == 0 || n > 5 * 1024 * 1024)
    {
        return Err(AppError::Forbidden(
            "Expected a verified JPEG or PNG image up to 5 MB".into(),
        ));
    }
    Ok(())
}

fn configured_sender(state: &AppState) -> Result<String, AppError> {
    state
        .config
        .crm_meta_phone_id()
        .map_err(AppError::Forbidden)?
        .filter(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()))
        .ok_or_else(|| AppError::BadRequest("Meta sender is not configured".into()))
}

#[derive(Deserialize)]
pub struct SenderQuery {
    sender: Option<String>,
}

fn selected_sender(state: &AppState, query: &SenderQuery) -> Result<String, AppError> {
    let sender = match query.sender.as_deref() {
        None => return configured_sender(state),
        Some("primary") => state.config.meta_whatsapp_phone_number_id.clone(),
        Some("secondary") => state
            .config
            .secondary_meta_sender()
            .map_err(AppError::Forbidden)?
            .map(|sender| sender.phone_id),
        _ => {
            return Err(AppError::BadRequest(
                "Invalid WhatsApp sender selection".into(),
            ))
        }
    };
    sender
        .filter(|id| !id.is_empty() && id.bytes().all(|c| c.is_ascii_digit()))
        .ok_or_else(|| AppError::BadRequest("Selected WhatsApp sender is not configured".into()))
}

fn valid_phone(value: &str) -> bool {
    (8..=15).contains(&value.len())
        && !value.starts_with('0')
        && value.bytes().all(|c| c.is_ascii_digit())
}
fn valid_message_id(value: &str) -> bool {
    value.starts_with("wamid.") && value.len() <= 200
}
fn safe_text(text: &str) -> String {
    text.chars().filter(|c| *c != '\0').take(4096).collect()
}
fn safe_short(text: &str, max_len: usize) -> String {
    text.chars().filter(|c| *c != '\0').take(max_len).collect()
}
fn provider_message_time(message: &Value) -> DateTime<Utc> {
    let seconds = message["timestamp"]
        .as_str()
        .and_then(|s| s.parse::<i64>().ok());
    seconds
        .and_then(|s| DateTime::<Utc>::from_timestamp(s, 0))
        .filter(|dt| *dt <= Utc::now() + chrono::Duration::minutes(5))
        .unwrap_or_else(|| Utc::now() - chrono::Duration::hours(25))
}

#[derive(Debug, Clone, PartialEq)]
struct ParsedInbound {
    kind: &'static str,
    body: String,
    media_id: Option<String>,
    media_mime: Option<String>,
    media_filename: Option<String>,
    latitude: Option<f64>,
    longitude: Option<f64>,
    location_name: Option<String>,
    reaction_target_id: Option<String>,
    reaction_emoji: Option<String>,
    peer_bsuid: Option<String>,
    ctwa_clid: Option<String>,
    metadata: Value,
}

fn parse_inbound_message(message: &Value) -> ParsedInbound {
    let mut parsed = ParsedInbound {
        kind: "other",
        body: String::new(),
        media_id: None,
        media_mime: None,
        media_filename: None,
        latitude: None,
        longitude: None,
        location_name: None,
        reaction_target_id: None,
        reaction_emoji: None,
        peer_bsuid: message["from_user_id"]
            .as_str()
            .or_else(|| message["user_id"].as_str())
            .map(|s| safe_short(s, 128)),
        ctwa_clid: message["referral"]["ctwa_clid"]
            .as_str()
            .map(|s| safe_short(s, 128)),
        metadata: json!({}),
    };

    match message["type"].as_str().unwrap_or("") {
        "text" => {
            parsed.kind = "text";
            parsed.body = safe_text(message["text"]["body"].as_str().unwrap_or(""));
        }
        "button" => {
            parsed.kind = "button";
            let label = message["button"]["text"]
                .as_str()
                .or_else(|| message["button"]["payload"].as_str())
                .unwrap_or("[Button reply]");
            parsed.body = safe_text(label);
            if let Some(payload) = message["button"]["payload"].as_str() {
                parsed.metadata = json!({ "payload": safe_short(payload, 256) });
            }
        }
        "interactive" => {
            parsed.kind = "interactive";
            let inter = &message["interactive"];
            match inter["type"].as_str().unwrap_or("") {
                "button_reply" => {
                    let title = inter["button_reply"]["title"]
                        .as_str()
                        .unwrap_or("[Button reply]");
                    let id = inter["button_reply"]["id"].as_str().unwrap_or("");
                    parsed.body = safe_text(title);
                    parsed.metadata = json!({
                        "interactive_type": "button_reply",
                        "action_id": safe_short(id, 128)
                    });
                }
                "list_reply" => {
                    let title = inter["list_reply"]["title"]
                        .as_str()
                        .unwrap_or("[List selection]");
                    let desc = inter["list_reply"]["description"].as_str().unwrap_or("");
                    let id = inter["list_reply"]["id"].as_str().unwrap_or("");
                    parsed.body = if desc.is_empty() {
                        safe_text(title)
                    } else {
                        safe_text(&format!("{title} — {desc}"))
                    };
                    parsed.metadata = json!({
                        "interactive_type": "list_reply",
                        "action_id": safe_short(id, 128)
                    });
                }
                "nfm_reply" => {
                    let name = inter["nfm_reply"]["name"].as_str().unwrap_or("Flow");
                    let body = inter["nfm_reply"]["body"].as_str().unwrap_or("Submitted");
                    parsed.body = safe_text(&format!("[Flow: {name}] {body}"));
                    parsed.metadata = json!({
                        "interactive_type": "nfm_reply",
                        "flow_name": safe_short(name, 128)
                    });
                }
                other => {
                    parsed.body = safe_text(&format!("[Interactive: {other}]"));
                }
            }
        }
        "image" => {
            parsed.kind = "image";
            let obj = &message["image"];
            parsed.media_id = obj["id"].as_str().map(|s| safe_short(s, 128));
            parsed.media_mime = obj["mime_type"].as_str().map(|s| safe_short(s, 128));
            let caption = obj["caption"].as_str().unwrap_or("").trim();
            parsed.body = if caption.is_empty() {
                "[Image]".into()
            } else {
                safe_text(caption)
            };
        }
        "video" => {
            parsed.kind = "video";
            let obj = &message["video"];
            parsed.media_id = obj["id"].as_str().map(|s| safe_short(s, 128));
            parsed.media_mime = obj["mime_type"].as_str().map(|s| safe_short(s, 128));
            let caption = obj["caption"].as_str().unwrap_or("").trim();
            parsed.body = if caption.is_empty() {
                "[Video]".into()
            } else {
                safe_text(caption)
            };
        }
        "audio" => {
            parsed.kind = "audio";
            let obj = &message["audio"];
            parsed.media_id = obj["id"].as_str().map(|s| safe_short(s, 128));
            parsed.media_mime = obj["mime_type"].as_str().map(|s| safe_short(s, 128));
            let is_voice = obj["voice"].as_bool().unwrap_or(false);
            parsed.body = if is_voice {
                "[Voice message]".into()
            } else {
                "[Audio]".into()
            };
            parsed.metadata = json!({ "voice": is_voice });
        }
        "document" => {
            parsed.kind = "document";
            let obj = &message["document"];
            parsed.media_id = obj["id"].as_str().map(|s| safe_short(s, 128));
            parsed.media_mime = obj["mime_type"].as_str().map(|s| safe_short(s, 128));
            parsed.media_filename = obj["filename"].as_str().map(|s| safe_short(s, 255));
            let fname = parsed.media_filename.as_deref().unwrap_or("Document");
            let caption = obj["caption"].as_str().unwrap_or("").trim();
            parsed.body = if caption.is_empty() {
                safe_text(fname)
            } else {
                safe_text(&format!("{fname} — {caption}"))
            };
        }
        "sticker" => {
            parsed.kind = "sticker";
            let obj = &message["sticker"];
            parsed.media_id = obj["id"].as_str().map(|s| safe_short(s, 128));
            parsed.media_mime = obj["mime_type"].as_str().map(|s| safe_short(s, 128));
            let animated = obj["animated"].as_bool().unwrap_or(false);
            parsed.body = if animated {
                "[Animated sticker]".into()
            } else {
                "[Sticker]".into()
            };
            parsed.metadata = json!({ "animated": animated });
        }
        "location" => {
            parsed.kind = "location";
            let obj = &message["location"];
            parsed.latitude = obj["latitude"].as_f64();
            parsed.longitude = obj["longitude"].as_f64();
            parsed.location_name = obj["name"].as_str().map(|s| safe_short(s, 255));
            let address = obj["address"].as_str().unwrap_or("").trim();
            let label = parsed.location_name.as_deref().unwrap_or("Shared location");
            parsed.body = match (parsed.latitude, parsed.longitude) {
                (Some(lat), Some(lng)) if !address.is_empty() => {
                    safe_text(&format!("{label} ({address}) [{lat:.5}, {lng:.5}]"))
                }
                (Some(lat), Some(lng)) => safe_text(&format!("{label} [{lat:.5}, {lng:.5}]")),
                _ => safe_text(label),
            };
            if !address.is_empty() {
                parsed.metadata = json!({ "address": safe_short(address, 255) });
            }
        }
        "contacts" => {
            parsed.kind = "contacts";
            let entries: Vec<String> = message["contacts"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .take(10)
                        .filter_map(|c| {
                            let name = c["name"]["formatted_name"].as_str()?;
                            let phone = c["phones"][0]["phone"].as_str().unwrap_or("");
                            let clean_name = safe_short(name, 120);
                            Some(if phone.is_empty() {
                                clean_name
                            } else {
                                format!("{clean_name} ({})", safe_short(phone, 32))
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            parsed.body = if entries.is_empty() {
                "[Shared contact]".into()
            } else {
                safe_text(&format!("Shared contact: {}", entries.join(", ")))
            };
        }
        "reaction" => {
            parsed.kind = "reaction";
            let obj = &message["reaction"];
            parsed.reaction_target_id = obj["message_id"].as_str().map(|s| safe_short(s, 200));
            parsed.reaction_emoji = obj["emoji"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(|s| safe_short(s, 32));
            parsed.body = match &parsed.reaction_emoji {
                Some(emoji) => safe_text(&format!("Reacted {emoji}")),
                None => "Removed reaction".into(),
            };
        }
        "order" => {
            parsed.kind = "order";
            let count = message["order"]["product_items"]
                .as_array()
                .map_or(0, Vec::len);
            parsed.body = format!("[WhatsApp Order: {count} item(s)]");
        }
        "system" => {
            parsed.kind = "system";
            parsed.body = safe_text(
                message["system"]["body"]
                    .as_str()
                    .unwrap_or("[System update]"),
            );
        }
        "unsupported" => {
            parsed.kind = "unsupported";
            let fallback = "Format not supported by Meta Cloud API (e.g. poll or view-once)";
            let detail = message["errors"][0]["error_data"]["details"]
                .as_str()
                .or_else(|| message["errors"][0]["title"].as_str())
                .unwrap_or(fallback);
            parsed.body = safe_text(&format!("[Unsupported: {detail}]"));
        }
        other => {
            parsed.kind = "other";
            let label = if other.is_empty() { "unknown" } else { other };
            parsed.body = safe_text(&format!("[WhatsApp message type: {label}]"));
        }
    }

    parsed
}

pub(crate) async fn ingest_verified_message(
    state: &AppState,
    tx: &mut sqlx::PgConnection,
    recipient_id: &str,
    message: &Value,
) -> Result<bool, AppError> {
    // The signed webhook has already verified the WABA/phone pair. Preserve
    // inbound messages and global STOP from either configured sender.
    let secondary = state
        .config
        .secondary_meta_sender()
        .map_err(AppError::Forbidden)?;
    if state.config.meta_whatsapp_phone_number_id.as_deref() != Some(recipient_id)
        && !secondary.is_some_and(|sender| sender.phone_id == recipient_id)
    {
        return Ok(false);
    }
    let Some(id) = message["id"].as_str().filter(|s| valid_message_id(s)) else {
        return Ok(false);
    };
    let Some(from) = message["from"].as_str().filter(|s| valid_phone(s)) else {
        return Ok(false);
    };
    let parsed = parse_inbound_message(message);
    let received_at = provider_message_time(message);
    let inserted = sqlx::query(
        "INSERT INTO admin_whatsapp_messages
          (provider_message_id,sender_phone_id,customer_phone,direction,kind,body,status,
           received_at,media_id,media_mime,media_filename,latitude,longitude,location_name,
           reaction_target_id,reaction_emoji,peer_bsuid,ctwa_clid,metadata)
         VALUES ($1,$2,$3,'IN',$4,$5,'received',$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17)
         ON CONFLICT (provider_message_id) DO NOTHING",
    )
    .bind(id)
    .bind(recipient_id)
    .bind(from)
    .bind(parsed.kind)
    .bind(parsed.body)
    .bind(received_at)
    .bind(parsed.media_id)
    .bind(parsed.media_mime)
    .bind(parsed.media_filename)
    .bind(parsed.latitude)
    .bind(parsed.longitude)
    .bind(parsed.location_name)
    .bind(parsed.reaction_target_id)
    .bind(parsed.reaction_emoji)
    .bind(parsed.peer_bsuid)
    .bind(parsed.ctwa_clid)
    .bind(parsed.metadata)
    .execute(tx)
    .await?;
    Ok(inserted.rows_affected() == 1)
}
pub async fn mark_verified_status(
    state: &AppState,
    provider_id: &str,
    status: &str,
    sender_id: &str,
) -> Result<(), AppError> {
    reconcile_inbox_status(&state.db, provider_id, status, sender_id).await?;
    Ok(())
}

async fn reconcile_inbox_status(
    db: &sqlx::PgPool,
    provider_id: &str,
    status: &str,
    sender_id: &str,
) -> Result<(), sqlx::Error> {
    if !valid_message_id(provider_id) || !matches!(status, "sent" | "delivered" | "read" | "failed")
    {
        return Ok(());
    }
    // Late out-of-order callbacks cannot downgrade delivered/read states.
    sqlx::query(
        "UPDATE admin_whatsapp_messages SET status=$2
         WHERE provider_message_id=$1 AND direction='OUT' AND sender_phone_id=$3
           AND (
               (CASE status WHEN 'read' THEN 4 WHEN 'delivered' THEN 3
                    WHEN 'sent' THEN 2 WHEN 'accepted' THEN 1 ELSE 0 END)
               < (CASE $2 WHEN 'read' THEN 4 WHEN 'delivered' THEN 3
                    WHEN 'sent' THEN 2 WHEN 'accepted' THEN 1 ELSE 0 END)
               OR ($2='failed' AND status IN ('accepted','sent','uncertain'))
           )
           AND (status NOT IN ('delivered','read') OR $2 <> 'failed')",
    )
    .bind(provider_id)
    .bind(status)
    .bind(sender_id)
    .execute(db)
    .await?;
    Ok(())
}
pub async fn stats(
    State(state): State<AppState>,
    admin: WebAdmin,
    Query(query): Query<SenderQuery>,
) -> Result<Json<Value>, AppError> {
    admin.require("support.manage")?;
    let sender = selected_sender(&state, &query)?;
    let counts: Value = sqlx::query_scalar(
        "SELECT jsonb_build_object(
          'conversations',COUNT(DISTINCT customer_phone),
          'unread',COUNT(*) FILTER (WHERE direction='IN' AND read_at IS NULL),
          'incoming_today',COUNT(*) FILTER (WHERE direction='IN' AND received_at>=NOW()-INTERVAL '1 day'))
         FROM admin_whatsapp_messages WHERE sender_phone_id=$1",
    )
    .bind(&sender)
    .fetch_one(&state.db)
    .await?;
    let replies_enabled = std::env::var("ADMIN_WHATSAPP_REPLIES_ENABLED")
        .ok()
        .as_deref()
        == Some("true");
    Ok(Json(json!({
        "counts": counts,
        "replies_enabled": replies_enabled,
        "secondary_sender_enabled": state.config.secondary_meta_sender().map_err(AppError::Forbidden)?.is_some()
    })))
}
pub async fn chats(
    State(state): State<AppState>,
    admin: WebAdmin,
    Query(query): Query<SenderQuery>,
) -> Result<Json<Value>, AppError> {
    admin.require("support.manage")?;
    let sender = selected_sender(&state, &query)?;
    let threads: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('phone',c.customer_phone,
           'latest_body',c.body,'latest_kind',c.kind,'latest_at',c.received_at,
           'latest_direction',c.direction,
           'unread',(SELECT COUNT(*) FROM admin_whatsapp_messages m
             WHERE m.sender_phone_id=c.sender_phone_id AND m.customer_phone=c.customer_phone
             AND m.direction='IN' AND m.read_at IS NULL),
           'last_inbound',(SELECT MAX(m.received_at) FROM admin_whatsapp_messages m
             WHERE m.sender_phone_id=c.sender_phone_id AND m.customer_phone=c.customer_phone AND m.direction='IN'))
         FROM (SELECT DISTINCT ON (sender_phone_id,customer_phone)
            sender_phone_id,customer_phone,body,kind,received_at,direction,id
            FROM admin_whatsapp_messages WHERE sender_phone_id=$1
            ORDER BY sender_phone_id,customer_phone,received_at DESC,id DESC) c
         ORDER BY c.received_at DESC LIMIT 100",
    )
    .bind(&sender)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(json!({"threads":threads})))
}
pub async fn messages(
    State(state): State<AppState>,
    admin: WebAdmin,
    Query(query): Query<SenderQuery>,
    Path(phone): Path<String>,
) -> Result<Json<Value>, AppError> {
    admin.require("support.manage")?;
    if !valid_phone(&phone) {
        return Err(AppError::BadRequest("Invalid WhatsApp phone".into()));
    }
    let sender = selected_sender(&state, &query)?;
    let items: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object(
           'id',m.id,'direction',m.direction,'kind',m.kind,'body',m.body,
           'status',m.status,'at',m.received_at,
           'media_id',m.media_id,'media_mime',m.media_mime,'media_filename',m.media_filename,
           'latitude',m.latitude,'longitude',m.longitude,'location_name',m.location_name,
           'reaction_target_id',m.reaction_target_id,'reaction_emoji',m.reaction_emoji)
         FROM (SELECT * FROM admin_whatsapp_messages
           WHERE sender_phone_id=$1 AND customer_phone=$2
           ORDER BY received_at DESC,id DESC LIMIT 100) m
         ORDER BY m.received_at,m.id",
    )
    .bind(&sender)
    .bind(&phone)
    .fetch_all(&state.db)
    .await?;
    let can_reply: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM admin_whatsapp_messages
          WHERE sender_phone_id=$1 AND customer_phone=$2 AND direction='IN'
            AND received_at > NOW()-INTERVAL '24 hours'
            AND received_at <= NOW()+INTERVAL '5 minutes')",
    )
    .bind(&sender)
    .bind(&phone)
    .fetch_one(&state.db)
    .await?;
    let replies_enabled = std::env::var("ADMIN_WHATSAPP_REPLIES_ENABLED")
        .ok()
        .as_deref()
        == Some("true");
    Ok(Json(json!({
        "phone": phone,
        "sender_phone_id": sender,
        "messages": items,
        "within_customer_service_window": can_reply,
        "replies_enabled": replies_enabled
    })))
}
pub async fn mark_read(
    State(state): State<AppState>,
    admin: WebAdmin,
    Query(query): Query<SenderQuery>,
    Path(phone): Path<String>,
) -> Result<Json<Value>, AppError> {
    admin.require("support.manage")?;
    if !valid_phone(&phone) {
        return Err(AppError::BadRequest("Invalid WhatsApp phone".into()));
    }
    let sender = selected_sender(&state, &query)?;
    sqlx::query(
        "UPDATE admin_whatsapp_messages SET read_at=NOW()
        WHERE sender_phone_id=$1 AND customer_phone=$2 AND direction='IN' AND read_at IS NULL",
    )
    .bind(&sender)
    .bind(phone)
    .execute(&state.db)
    .await?;
    Ok(Json(json!({"success":true})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reply {
    pub message: String,
    pub request_id: Uuid,
}
pub async fn reply(
    State(state): State<AppState>,
    admin: WebAdmin,
    headers: HeaderMap,
    Path(phone): Path<String>,
    Query(query): Query<SenderQuery>,
    Json(body): Json<Reply>,
) -> Result<Json<Value>, AppError> {
    admin.require("support.manage")?;
    if std::env::var("ADMIN_WHATSAPP_REPLIES_ENABLED")
        .ok()
        .as_deref()
        != Some("true")
    {
        return Err(AppError::Forbidden(
            "WhatsApp replies are not activated".into(),
        ));
    }
    if !valid_phone(&phone) {
        return Err(AppError::BadRequest("Invalid WhatsApp phone".into()));
    }
    let text = body.message.trim();
    if text.is_empty() || text.chars().count() > 1000 || text.contains('\0') {
        return Err(AppError::BadRequest(
            "Reply must be 1–1000 characters".into(),
        ));
    }
    let sender = selected_sender(&state, &query)?;
    let token = state
        .config
        .meta_whatsapp_token
        .as_deref()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AppError::Forbidden("Meta sender token unavailable".into()))?;
    crate::routes::control_center_routes::require_recent_step_up(&state, &admin, &headers).await?;
    // No template-free outbound after the Meta 24h customer-service window.
    let in_window: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM admin_whatsapp_messages
         WHERE sender_phone_id=$1 AND customer_phone=$2 AND direction='IN'
           AND received_at > NOW()-INTERVAL '24 hours'
           AND received_at <= NOW()+INTERVAL '5 minutes')",
    )
    .bind(&sender)
    .bind(&phone)
    .fetch_one(&state.db)
    .await?;
    if !in_window {
        return Err(AppError::Forbidden(
            "Customer service window closed: send an approved template message to reopen".into(),
        ));
    }
    let already: Option<String> = sqlx::query_scalar(
        "SELECT status FROM admin_whatsapp_messages
         WHERE request_id=$1 AND sender_phone_id=$2 AND customer_phone=$3 AND direction='OUT'",
    )
    .bind(body.request_id)
    .bind(&sender)
    .bind(&phone)
    .fetch_optional(&state.db)
    .await?;
    if let Some(status) = already {
        return Ok(Json(json!({"status":status,"repeated_request":true})));
    }
    let allowed: bool = sqlx::query_scalar(
        "SELECT (SELECT COUNT(*) FROM admin_whatsapp_messages
          WHERE direction='OUT' AND sender_phone_id=$1 AND received_at>NOW()-INTERVAL '1 day') < 100
         AND (SELECT COUNT(*) FROM admin_whatsapp_messages
          WHERE direction='OUT' AND sender_phone_id=$1 AND customer_phone=$2
          AND received_at>NOW()-INTERVAL '1 hour') < 10",
    )
    .bind(&sender)
    .bind(&phone)
    .fetch_one(&state.db)
    .await?;
    if !allowed {
        return Err(AppError::RateLimited(
            "Manual inbox reply limit reached".into(),
        ));
    }
    let url = meta_graph_endpoint(&state.config.meta_graph_api_version, &sender, "messages")?;
    // Reserve before I/O: unknown provider result must never be automatically sent again.
    let reserved = sqlx::query(
        "INSERT INTO admin_whatsapp_messages
           (sender_phone_id,customer_phone,direction,kind,body,status,operator_id,request_id)
         VALUES($1,$2,'OUT','text',$3,'uncertain',$4,$5)
         ON CONFLICT (request_id) DO NOTHING",
    )
    .bind(&sender)
    .bind(&phone)
    .bind(text)
    .bind(admin.user_id)
    .bind(body.request_id)
    .execute(&state.db)
    .await?;
    if reserved.rows_affected() != 1 {
        return Err(AppError::Conflict(
            "Reply request already reserved; refresh conversation".into(),
        ));
    }
    let client = reqwest::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|_| AppError::InternalError("HTTP client unavailable".into()))?;
    let response = client
        .post(url)
        .bearer_auth(token)
        .json(&json!({
            "messaging_product":"whatsapp","recipient_type":"individual","to":phone,
            "type":"text","text":{"preview_url":false,"body":text}
        }))
        .send()
        .await;
    let (status, id) = match response {
        Ok(value) if value.status().is_success() => {
            let data: Value = value.json().await.unwrap_or(Value::Null);
            match data["messages"][0]["id"]
                .as_str()
                .filter(|s| valid_message_id(s))
            {
                Some(id) => ("accepted", Some(id.to_string())),
                None => ("uncertain", None),
            }
        }
        Ok(value) if value.status().is_client_error() => ("failed", None),
        _ => ("uncertain", None),
    };
    sqlx::query(
        "UPDATE admin_whatsapp_messages SET status=$2,provider_message_id=$3
         WHERE request_id=$1 AND status='uncertain'",
    )
    .bind(body.request_id)
    .bind(status)
    .bind(id)
    .execute(&state.db)
    .await?;
    sqlx::query(
        "INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
        VALUES($1,'admin.whatsapp.reply','whatsapp_message',$2,$3)",
    )
    .bind(admin.user_id)
    .bind(body.request_id.to_string())
    .bind(json!({"status":status,"message_body_logged":false}))
    .execute(&state.db)
    .await?;
    Ok(Json(json!({"status":status,"request_id":body.request_id})))
}

/// Streams an inbound WhatsApp media asset via Meta's Media API for authenticated
/// Central Admin operators. Enforces HTTPS-only transport and Meta CDN host allow-listing.
pub async fn media_proxy(
    State(state): State<AppState>,
    admin: WebAdmin,
    Query(query): Query<SenderQuery>,
    Path(media_id): Path<String>,
) -> Result<Response, AppError> {
    admin.require("support.manage")?;
    let token = state
        .config
        .meta_whatsapp_token
        .as_deref()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AppError::Forbidden("Meta sender token unavailable".into()))?;
    let sender = selected_sender(&state, &query)?;
    let info_url = meta_media_lookup_url(&state.config.meta_graph_api_version, &media_id)?;
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM admin_whatsapp_messages
         WHERE media_id=$1 AND sender_phone_id=$2 AND direction='IN')",
    )
    .bind(&media_id)
    .bind(&sender)
    .fetch_one(&state.db)
    .await?;
    if !exists {
        return Err(AppError::NotFound(
            "Media not recorded for selected sender".into(),
        ));
    }
    let client = reqwest::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|_| AppError::InternalError("HTTP client unavailable".into()))?;
    let info_resp = client
        .get(info_url)
        .query(&[("phone_number_id", sender.as_str())])
        .bearer_auth(token)
        .send()
        .await
        .map_err(|_| AppError::InternalError("Unable to reach Meta Media API".into()))?;
    if matches!(info_resp.status().as_u16(), 400 | 404) {
        return Err(AppError::NotFound(
            "Media expired or unavailable (Meta retains inbound media IDs for 7 days)".into(),
        ));
    }
    let info_json: Value = info_resp
        .json()
        .await
        .map_err(|_| AppError::InternalError("Invalid Meta Media API response".into()))?;
    let download_url = info_json["url"]
        .as_str()
        .ok_or_else(|| AppError::NotFound("Meta media URL missing".into()))?;
    let parsed_cdn = reqwest::Url::parse(download_url)
        .map_err(|_| AppError::InternalError("Malformed Meta media URL".into()))?;
    let host = parsed_cdn.host_str().unwrap_or("");
    if parsed_cdn.scheme() != "https"
        || (!host.ends_with(".fbsbx.com")
            && !host.ends_with(".facebook.com")
            && !host.ends_with(".whatsapp.net"))
    {
        return Err(AppError::Forbidden(
            "Refused to proxy non-Meta media host".into(),
        ));
    }
    let mime_type = info_json["mime_type"]
        .as_str()
        .unwrap_or("application/octet-stream")
        .to_string();
    let media_resp = client
        .get(parsed_cdn)
        .bearer_auth(token)
        .header(header::USER_AGENT, "TrackMyRMC-Admin/2.0")
        .send()
        .await
        .map_err(|_| AppError::InternalError("Unable to download Meta media asset".into()))?;
    if !media_resp.status().is_success() {
        return Err(AppError::NotFound("Meta media download failed".into()));
    }
    let bytes = media_resp
        .bytes()
        .await
        .map_err(|_| AppError::InternalError("Unable to read Meta media stream".into()))?;
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        mime_type
            .parse()
            .unwrap_or_else(|_| header::HeaderValue::from_static("application/octet-stream")),
    );
    headers.insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("private, max-age=240"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        header::HeaderValue::from_static("nosniff"),
    );
    Ok((StatusCode::OK, headers, Body::from(bytes)).into_response())
}

/// Lists APPROVED Meta WhatsApp templates for the "Send Template to Reopen" picker.
pub async fn list_approved_templates(
    State(state): State<AppState>,
    admin: WebAdmin,
    Query(query): Query<SenderQuery>,
) -> Result<Json<Value>, AppError> {
    admin.require("support.manage")?;
    let token = state
        .config
        .meta_whatsapp_token
        .as_deref()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AppError::Forbidden("Meta token unavailable".into()))?;
    let sender = selected_sender(&state, &query)?;
    let waba = if state.config.meta_whatsapp_phone_number_id.as_deref() == Some(sender.as_str()) {
        state.config.meta_whatsapp_waba_id.clone()
    } else {
        state
            .config
            .crm_meta_waba_id()
            .map_err(AppError::Forbidden)?
    }
    .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
    .ok_or_else(|| AppError::Forbidden("Meta WABA ID not configured".into()))?;
    let url = meta_graph_endpoint(
        &state.config.meta_graph_api_version,
        &waba,
        "message_templates",
    )?;
    let client = reqwest::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(12))
        .build()
        .map_err(|_| AppError::InternalError("HTTP client unavailable".into()))?;
    let mut templates = Vec::new();
    let mut cursors = HashSet::new();
    let mut after: Option<String> = None;
    // Use only opaque cursors against the original HTTPS endpoint, never provider URLs.
    // Bound pagination and fail explicitly instead of returning an incomplete approved list.
    for _ in 0..40 {
        let mut request = client.get(url.clone()).bearer_auth(token).query(&[
            ("fields", "name,status,category,language,components"),
            ("status", "APPROVED"),
            ("limit", "50"),
        ]);
        if let Some(cursor) = after.as_deref() {
            request = request.query(&[("after", cursor)]);
        }
        let resp = request
            .send()
            .await
            .map_err(|_| AppError::InternalError("Unable to load approved templates".into()))?;
        if !resp.status().is_success() {
            return Err(AppError::Forbidden(
                "Meta template lookup failed; check WABA permissions".into(),
            ));
        }
        let data: Value = resp
            .json()
            .await
            .map_err(|_| AppError::InternalError("Invalid Meta template response".into()))?;
        let items = data["data"]
            .as_array()
            .ok_or_else(|| AppError::InternalError("Invalid Meta template list".into()))?;
        templates.extend(
            items
                .iter()
                .filter(|item| item["status"].as_str() == Some("APPROVED"))
                .filter_map(|item| {
                    let category = item["category"].as_str()?;
                    if !matches!(category, "MARKETING" | "UTILITY") {
                        return None;
                    }
                    let image = category == "MARKETING"
                        && supports_template_contract(item, TemplateContract::StaticImage);
                    if !image && !supports_template_contract(item, TemplateContract::StaticText) {
                        return None;
                    }
                    Some(json!({
                        "name": item["name"],
                        "language": item["language"],
                        "category": category,
                        "image_required": image
                    }))
                }),
        );
        if data["paging"]["next"].is_null() {
            return Ok(Json(json!({ "templates": templates })));
        }
        let cursor = data["paging"]["cursors"]["after"]
            .as_str()
            .filter(|value| !value.is_empty() && value.len() <= 2048)
            .ok_or_else(|| AppError::InternalError("Invalid Meta pagination cursor".into()))?;
        if !cursors.insert(cursor.to_owned()) {
            return Err(AppError::InternalError(
                "Meta template pagination repeated a cursor".into(),
            ));
        }
        after = Some(cursor.to_owned());
    }
    Err(AppError::InternalError(
        "Meta template pagination exceeded its safety limit".into(),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReopenTemplateRequest {
    pub template_name: String,
    pub language_code: String,
    pub category: Option<String>,
    pub image_media_id: Option<String>,
    pub expected_sender_phone_id: Option<String>,
    #[serde(default)]
    pub body_params: Vec<String>,
    pub request_id: Uuid,
}

/// Sends an approved Meta Template Message to reopen a chat whose 24-hour customer
/// service window has expired. Once the customer replies, Meta opens a fresh 24h window.
pub async fn reopen_template(
    State(state): State<AppState>,
    admin: WebAdmin,
    headers: HeaderMap,
    Path(phone): Path<String>,
    Query(query): Query<SenderQuery>,
    Json(body): Json<ReopenTemplateRequest>,
) -> Result<Json<Value>, AppError> {
    admin.require("support.manage")?;
    if std::env::var("ADMIN_WHATSAPP_REPLIES_ENABLED")
        .ok()
        .as_deref()
        != Some("true")
    {
        return Err(AppError::Forbidden(
            "WhatsApp replies are not activated".into(),
        ));
    }
    if !valid_phone(&phone) {
        return Err(AppError::BadRequest("Invalid WhatsApp phone".into()));
    }
    let tpl_name = body.template_name.trim();
    let lang = body.language_code.trim();
    if tpl_name.is_empty()
        || tpl_name.len() > 128
        || !tpl_name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    {
        return Err(AppError::BadRequest(
            "Template name must use lowercase letters, digits, or underscores".into(),
        ));
    }
    if lang.is_empty()
        || lang.len() > 16
        || !lang
            .bytes()
            .all(|b| b.is_ascii_alphabetic() || b == b'_' || b == b'-')
    {
        return Err(AppError::BadRequest(
            "Invalid template language code".into(),
        ));
    }
    if !body.body_params.is_empty() {
        return Err(AppError::BadRequest(
            "Only verified static templates are supported for inbox reopening".into(),
        ));
    }
    let sender = selected_sender(&state, &query)?;
    if body.expected_sender_phone_id.as_deref() != Some(sender.as_str()) {
        return Err(AppError::Conflict(
            "Sender changed or was not confirmed; refresh the conversation".into(),
        ));
    }
    let primary = state.config.meta_whatsapp_phone_number_id.as_deref() == Some(sender.as_str());
    let category = body.category.as_deref().unwrap_or("MARKETING");
    if !matches!(category, "MARKETING" | "UTILITY") || (!primary && category == "UTILITY") {
        return Err(AppError::Forbidden(
            "Utility templates must use the primary sender".into(),
        ));
    }
    if category == "MARKETING" && !crate::routes::admin_campaign::activation_enabled() {
        return Err(AppError::Forbidden(
            "Marketing sends are not activated for this release".into(),
        ));
    }
    let waba = if primary {
        state.config.meta_whatsapp_waba_id.clone()
    } else {
        state
            .config
            .crm_meta_waba_id()
            .map_err(AppError::Forbidden)?
    }
    .ok_or_else(|| AppError::Forbidden("Meta WABA ID not configured".into()))?;
    let image_id = body.image_media_id.as_deref();
    if image_id.is_some() && category != "MARKETING" {
        return Err(AppError::BadRequest(
            "Image invitations require a Marketing template".into(),
        ));
    }
    let contract = if image_id.is_some() {
        TemplateContract::StaticImage
    } else {
        TemplateContract::StaticText
    };
    crate::routes::control_center_routes::require_recent_step_up(&state, &admin, &headers).await?;
    require_template_contract(&state, &waba, tpl_name, lang, category, contract).await?;
    if let Some(id) = image_id {
        verify_invitation_image(&state, &sender, id).await?;
    }
    let permitted: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM admin_whatsapp_messages
           WHERE sender_phone_id=$1 AND customer_phone=$2 AND direction='IN')
         AND NOT EXISTS(SELECT 1 FROM admin_whatsapp_messages
           WHERE sender_phone_id=$1 AND customer_phone=$2 AND direction='IN'
             AND received_at>NOW()-INTERVAL '24 hours' AND received_at<=NOW()+INTERVAL '5 minutes')
         AND (CASE WHEN $3='MARKETING' THEN EXISTS(
             SELECT 1 FROM admin_marketing_contacts c
             WHERE c.phone_e164='+'||$2 AND c.consent_status='OPTED_IN'
               AND c.consent_sender_phone_id=$1 AND c.consent_recorded_at IS NOT NULL
               AND NOT EXISTS(SELECT 1 FROM whatsapp_marketing_opt_outs o WHERE o.phone_e164=c.phone_e164))
           ELSE EXISTS(SELECT 1 FROM dispatch_whatsapp_contacts c
             JOIN orders o ON o.id=c.order_id
             WHERE c.phone_e164='+'||$2 AND c.opted_in
               AND o.delivery_date>=CURRENT_DATE-1 AND o.delivery_date<=CURRENT_DATE+1)
           END)",
    )
    .bind(&sender)
    .bind(&phone)
    .bind(category)
    .fetch_one(&state.db)
    .await?;
    if !permitted {
        return Err(AppError::Forbidden(
            "Reopen requires an expired inbound thread and current consent for this sender/category"
                .into(),
        ));
    }
    let token = state
        .config
        .meta_whatsapp_token
        .as_deref()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AppError::Forbidden("Meta sender token unavailable".into()))?;
    let already: Option<String> = sqlx::query_scalar(
        "SELECT status FROM admin_whatsapp_messages
         WHERE request_id=$1 AND sender_phone_id=$2 AND customer_phone=$3 AND direction='OUT'",
    )
    .bind(body.request_id)
    .bind(&sender)
    .bind(&phone)
    .fetch_optional(&state.db)
    .await?;
    if let Some(status) = already {
        return Ok(Json(json!({"status":status,"repeated_request":true})));
    }
    let allowed: bool = sqlx::query_scalar(
        "SELECT (SELECT COUNT(*) FROM admin_whatsapp_messages
          WHERE direction='OUT' AND sender_phone_id=$1 AND received_at>NOW()-INTERVAL '1 day') < 100
         AND (SELECT COUNT(*) FROM admin_whatsapp_messages
          WHERE direction='OUT' AND sender_phone_id=$1 AND customer_phone=$2
          AND received_at>NOW()-INTERVAL '1 hour') < 10",
    )
    .bind(&sender)
    .bind(&phone)
    .fetch_one(&state.db)
    .await?;
    if !allowed {
        return Err(AppError::RateLimited(
            "Manual inbox reply limit reached".into(),
        ));
    }
    let url = meta_graph_endpoint(&state.config.meta_graph_api_version, &sender, "messages")?;
    let summary = format!("[Template reopen: {tpl_name} ({lang})]");
    let reserved = sqlx::query(
        "INSERT INTO admin_whatsapp_messages
           (sender_phone_id,customer_phone,direction,kind,body,status,operator_id,request_id)
         VALUES($1,$2,'OUT','template',$3,'uncertain',$4,$5)
         ON CONFLICT (request_id) DO NOTHING",
    )
    .bind(&sender)
    .bind(&phone)
    .bind(&summary)
    .bind(admin.user_id)
    .bind(body.request_id)
    .execute(&state.db)
    .await?;

    if reserved.rows_affected() != 1 {
        return Err(AppError::Conflict(
            "Template request already reserved; refresh conversation".into(),
        ));
    }
    let template_obj = static_template_payload(tpl_name, lang, image_id);
    let client = reqwest::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|_| AppError::InternalError("HTTP client unavailable".into()))?;
    let response = client
        .post(url)
        .bearer_auth(token)
        .json(&json!({
            "messaging_product": "whatsapp",
            "recipient_type": "individual",
            "to": phone,
            "type": "template",
            "template": template_obj
        }))
        .send()
        .await;
    let (status, id) = match response {
        Ok(value) if value.status().is_success() => {
            let data: Value = value.json().await.unwrap_or(Value::Null);
            match data["messages"][0]["id"]
                .as_str()
                .filter(|s| valid_message_id(s))
            {
                Some(id) => ("accepted", Some(id.to_string())),
                None => ("uncertain", None),
            }
        }
        Ok(value) if value.status().is_client_error() => ("failed", None),
        _ => ("uncertain", None),
    };
    sqlx::query(
        "UPDATE admin_whatsapp_messages SET status=$2,provider_message_id=$3
         WHERE request_id=$1 AND status='uncertain'",
    )
    .bind(body.request_id)
    .bind(status)
    .bind(id)
    .execute(&state.db)
    .await?;
    sqlx::query(
        "INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
        VALUES($1,'admin.whatsapp.reopen_template','whatsapp_message',$2,$3)",
    )
    .bind(admin.user_id)
    .bind(body.request_id.to_string())
    .bind(json!({"status":status,"template":tpl_name,"language":lang,"sender_phone_id":sender,"category":category,"has_image":image_id.is_some()}))
    .execute(&state.db)
    .await?;
    Ok(Json(json!({"status":status,"request_id":body.request_id})))
}

// ============================================================================
// vCard (.vcf) Parser, +91 Normalizer & RMC Segment Classifier (Shared Utility)
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedVcfContact {
    pub phone: String,
    pub name: String,
    pub organization: Option<String>,
    pub rmc_segment: String,
}

/// Normalizes Indian mobile numbers to E.164 (`+91XXXXXXXXXX`) and preserves
/// valid international numbers with explicit `+` / `00` prefix.
pub fn normalize_in_phone(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let has_plus = trimmed.starts_with('+');
    let digits: String = trimmed.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() < 10 || digits.len() > 15 {
        return None;
    }
    let stripped = digits.strip_prefix("00").unwrap_or(&digits);
    if stripped.len() == 10 && matches!(stripped.as_bytes()[0], b'6'..=b'9') {
        return Some(format!("+91{stripped}"));
    }
    if stripped.len() == 11 && stripped.starts_with('0') {
        let local = &stripped[1..];
        if matches!(local.as_bytes()[0], b'6'..=b'9') {
            return Some(format!("+91{local}"));
        }
    }
    if stripped.len() == 12 && stripped.starts_with("91") {
        let local = &stripped[2..];
        if matches!(local.as_bytes()[0], b'6'..=b'9') {
            return Some(format!("+91{local}"));
        }
    }
    if (has_plus || digits.starts_with("00")) && (10..=15).contains(&stripped.len()) {
        return Some(format!("+{stripped}"));
    }
    None
}

pub fn detect_rmc_segment(name: &str, org: Option<&str>) -> String {
    let haystack = format!("{name} {}", org.unwrap_or("")).to_lowercase();
    let rmc_terms = [
        "rmc",
        "concrete",
        "ready mix",
        "readymix",
        "batching",
        "transit",
        "mixer",
    ];
    let infra_terms = [
        "infra",
        "buildcon",
        "developers",
        "construction",
        "builders",
        "projects",
    ];
    if rmc_terms.iter().any(|k| haystack.contains(k)) {
        "rmc_plant".into()
    } else if infra_terms.iter().any(|k| haystack.contains(k)) {
        "infra_contractor".into()
    } else {
        "general".into()
    }
}

fn decode_quoted_printable(input: &str) -> String {
    let cleaned = input.replace("=\r\n", "").replace("=\n", "");
    let bytes = cleaned.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let decoded = if bytes[i] == b'=' && i + 2 < bytes.len() {
            std::str::from_utf8(&bytes[i + 1..i + 3])
                .ok()
                .and_then(|hex| u8::from_str_radix(hex, 16).ok())
        } else {
            None
        };
        if let Some(val) = decoded {
            out.push(val);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).trim().to_string()
}

/// Parses RFC 6350 / vCard 2.1, 3.0, and 4.0 files into normalized, deduplicated contacts.
pub fn parse_vcard_contacts(raw_vcf: &str) -> Vec<ParsedVcfContact> {
    let normalized = raw_vcf.replace("\r\n", "\n");
    let mut unfolded: Vec<String> = Vec::new();
    for line in normalized.lines() {
        let is_cont = line.starts_with(' ') || line.starts_with('\t');
        match (is_cont, unfolded.last_mut()) {
            (true, Some(last)) => last.push_str(line[1..].trim_end()),
            _ => unfolded.push(line.to_string()),
        }
    }

    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut in_card = false;
    let mut fn_name: Option<String> = None;
    let mut n_name: Option<String> = None;
    let mut org: Option<String> = None;
    let mut phones: Vec<String> = Vec::new();

    for line in unfolded {
        let upper = line.trim().to_ascii_uppercase();
        if upper == "BEGIN:VCARD" {
            in_card = true;
            fn_name = None;
            n_name = None;
            org = None;
            phones.clear();
            continue;
        }
        if upper == "END:VCARD" && in_card {
            in_card = false;
            let resolved_name = fn_name
                .clone()
                .or_else(|| n_name.clone())
                .or_else(|| org.clone())
                .unwrap_or_else(|| "RMC Contact".into());
            for tel in &phones {
                let Some(e164) = normalize_in_phone(tel) else {
                    continue;
                };
                if !seen.insert(e164.clone()) {
                    continue;
                }
                let segment = detect_rmc_segment(&resolved_name, org.as_deref());
                out.push(ParsedVcfContact {
                    phone: e164,
                    name: safe_short(&resolved_name, 120),
                    organization: org.clone().map(|o| safe_short(&o, 120)),
                    rmc_segment: segment,
                });
            }
            continue;
        }
        if !in_card {
            continue;
        }
        let Some((prop_part, val_part)) = line.split_once(':') else {
            continue;
        };
        let prop_upper = prop_part.to_ascii_uppercase();
        let prop_clean = prop_upper.split('.').next_back().unwrap_or(&prop_upper);
        let prop_key = prop_clean.split(';').next().unwrap_or("");
        let is_qp = prop_upper.contains("ENCODING=QUOTED-PRINTABLE");
        let value = if is_qp {
            decode_quoted_printable(val_part)
        } else {
            val_part
                .replace("\\,", ",")
                .replace("\\;", ";")
                .trim()
                .to_string()
        };
        if value.is_empty() {
            continue;
        }
        match prop_key {
            "FN" => fn_name = Some(value),
            "N" => {
                let parts: Vec<&str> = value
                    .split(';')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .collect();
                if parts.len() >= 2 {
                    n_name = Some(format!("{} {}", parts[1], parts[0]));
                } else if let Some(first) = parts.first() {
                    n_name = Some((*first).to_string());
                }
            }
            "ORG" => {
                let clean = value.split(';').next().unwrap_or(&value).trim();
                if !clean.is_empty() {
                    org = Some(clean.to_string());
                }
            }
            "TEL" => phones.push(value),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[sqlx::test]
    async fn inbox_receipts_are_sender_scoped_and_monotonic(db: sqlx::PgPool) {
        sqlx::query(
            "INSERT INTO admin_whatsapp_messages
                (provider_message_id,sender_phone_id,customer_phone,direction,status)
             VALUES('wamid.fixture','1001','919000000001','OUT','accepted')",
        )
        .execute(&db)
        .await
        .unwrap();
        for (sender, incoming, expected) in [
            ("2002", "failed", "accepted"),
            ("1001", "failed", "failed"),
            ("1001", "delivered", "delivered"),
            ("1001", "failed", "delivered"),
            ("1001", "read", "read"),
            ("1001", "sent", "read"),
        ] {
            reconcile_inbox_status(&db, "wamid.fixture", incoming, sender)
                .await
                .unwrap();
            let stored: String = sqlx::query_scalar(
                "SELECT status FROM admin_whatsapp_messages WHERE provider_message_id='wamid.fixture'",
            )
            .fetch_one(&db)
            .await
            .unwrap();
            assert_eq!(stored, expected);
        }
    }

    #[test]
    fn rejects_invalid_customer_phone() {
        assert!(valid_phone("919876543210"));
        assert!(!valid_phone("919876543210;DROP"));
        assert!(!valid_phone("00000000000"));
    }
    #[test]
    fn parses_all_standard_whatsapp_message_types() {
        let img = parse_inbound_message(&json!({
            "type": "image",
            "image": {
                "id": "media_123",
                "mime_type": "image/jpeg",
                "caption": "Plant batching gate"
            }
        }));
        assert_eq!(img.kind, "image");
        assert_eq!(img.media_id.as_deref(), Some("media_123"));
        assert_eq!(img.body, "Plant batching gate");

        let doc = parse_inbound_message(&json!({
            "type": "document",
            "document": {
                "id": "doc_45",
                "mime_type": "application/pdf",
                "filename": "mix_design.pdf"
            }
        }));
        assert_eq!(doc.kind, "document");
        assert_eq!(doc.media_filename.as_deref(), Some("mix_design.pdf"));
        assert_eq!(doc.body, "mix_design.pdf");

        let loc = parse_inbound_message(&json!({
            "type": "location",
            "location": {
                "latitude": 18.9894,
                "longitude": 73.1175,
                "name": "Panvel RMC"
            }
        }));
        assert_eq!(loc.kind, "location");
        assert_eq!(loc.latitude, Some(18.9894));
        assert!(loc.body.contains("Panvel RMC"));

        let reaction = parse_inbound_message(&json!({
            "type": "reaction",
            "reaction": { "message_id": "wamid.abc", "emoji": "👍" }
        }));
        assert_eq!(reaction.kind, "reaction");
        assert_eq!(reaction.reaction_emoji.as_deref(), Some("👍"));
        assert_eq!(safe_text("a\u{0}b"), "ab");
    }
    #[test]
    fn meta_graph_api_rejects_cleartext_or_untrusted_destinations() {
        let url = meta_graph_endpoint("v24.0", "1234567890", "messages")
            .expect("valid Meta messages endpoint");
        assert_eq!(
            url.as_str(),
            "https://graph.facebook.com/v24.0/1234567890/messages"
        );
        assert_eq!(url.host_str(), Some("graph.facebook.com"));
        let templates = meta_graph_endpoint("v24.0", "1234567890", "message_templates")
            .expect("valid Meta templates endpoint");
        assert_eq!(templates.scheme(), "https");
        assert!(meta_graph_endpoint("http://evil.example", "1234567890", "messages").is_err());
        assert!(meta_graph_endpoint("v24.0", "12345/../../attacker", "messages").is_err());
        assert!(meta_graph_endpoint("v24.0", "1234567890", "redirect").is_err());
        assert!(meta_media_lookup_url("v24.0", "1234567890").is_ok());
        assert!(meta_media_lookup_url("v24.0", "../evil").is_err());
    }
    #[test]
    fn invalid_future_timestamp_never_extends_reply_window() {
        let dt = provider_message_time(&json!({"timestamp":"99999999999"}));
        assert!(dt < Utc::now() - chrono::Duration::hours(24));
    }
    #[test]
    fn parses_vcard_normalizes_indian_numbers_and_deduplicates() {
        let sample = concat!(
            "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Rajesh Patil\r\n",
            "ORG:Shree Ganesh RMC Concrete\r\n",
            "TEL;TYPE=CELL:098200 11223\r\n",
            "TEL;TYPE=WORK:+91 98200-11223\r\nEND:VCARD\r\n",
            "BEGIN:VCARD\r\nVERSION:3.0\r\nN:Deshmukh;Suresh;;;\r\n",
            "ORG:Apex Infra\r\nTEL:9765432109\r\nEND:VCARD\r\n",
        );
        let contacts = parse_vcard_contacts(sample);
        assert_eq!(contacts.len(), 2);
        assert_eq!(contacts[0].phone, "+919820011223");
        assert_eq!(contacts[0].rmc_segment, "rmc_plant");
        assert_eq!(contacts[1].name, "Suresh Deshmukh");
        assert_eq!(contacts[1].rmc_segment, "infra_contractor");
    }
}
