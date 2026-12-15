//! Manual WhatsApp invitation accounting, separate from Meta marketing.
use crate::{auth::control_center::WebAdmin, error::AppError, state::AppState};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;

fn valid_place(value: &str) -> bool {
    (3..=256).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn valid_phone(value: &str) -> bool {
    let Some(digits) = value.strip_prefix('+') else {
        return false;
    };
    (8..=15).contains(&digits.len())
        && !digits.starts_with('0')
        && digits.bytes().all(|b| b.is_ascii_digit())
}

fn validate_key(key: &str) -> Result<(), AppError> {
    if key.strip_prefix("place:").is_some_and(valid_place)
        || key
            .strip_prefix("plant:")
            .is_some_and(|id| Uuid::parse_str(id).is_ok())
    {
        return Ok(());
    }
    Err(AppError::BadRequest("Invalid plant identity".into()))
}

// The legacy audit resource_id is VARCHAR(100). Keep the complete identity
// in metadata and use a stable digest for keys that exceed that column.
fn audit_resource_id(key: &str) -> String {
    if key.len() <= 100 {
        key.to_owned()
    } else {
        format!("sha256:{:x}", Sha256::digest(key.as_bytes()))
    }
}

fn authorize(admin: &WebAdmin) -> Result<(), AppError> {
    admin.require("plant.view")?;
    admin.require("user.view")?;
    admin.require("support.manage")?;
    Ok(())
}

async fn canonical(
    db: &sqlx::PgPool,
    key: &str,
    label: &str,
) -> Result<(String, String), AppError> {
    validate_key(key)?;
    if let Some(id) = key.strip_prefix("plant:") {
        let id = Uuid::parse_str(id)
            .map_err(|_| AppError::BadRequest("Invalid plant identity".into()))?;
        let (name, place): (String, Option<String>) =
            sqlx::query_as("SELECT name,google_place_id FROM rmc_plants WHERE id=$1")
                .bind(id)
                .fetch_optional(db)
                .await?
                .ok_or_else(|| AppError::NotFound("Plant not found".into()))?;
        let key = match place {
            Some(place) if valid_place(&place) => format!("place:{place}"),
            _ => format!("plant:{id}"),
        };
        return Ok((key, name));
    }
    let label = label.trim();
    if !(2..=160).contains(&label.chars().count()) || label.chars().any(char::is_control) {
        return Err(AppError::BadRequest("Enter a valid plant name".into()));
    }
    Ok((key.to_string(), label.to_string()))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrepareInvite {
    key: String,
    name: String,
    phone: String,
    consent_confirmed: bool,
    resume: bool,
}

pub async fn prepare(
    State(state): State<AppState>,
    admin: WebAdmin,
    Json(body): Json<PrepareInvite>,
) -> Result<Json<Value>, AppError> {
    authorize(&admin)?;
    if !body.consent_confirmed || !valid_phone(&body.phone) {
        return Err(AppError::BadRequest(
            "Confirmed consent and valid international phone required".into(),
        ));
    }
    let (key, label) = canonical(&state.db, &body.key, &body.name).await?;
    let label: String = label.chars().take(160).collect();
    let mut tx = state.db.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 941))")
        .bind(&key)
        .execute(&mut *tx)
        .await?;
    let opted_out: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM whatsapp_marketing_opt_outs WHERE phone_e164=$1)
         OR EXISTS(SELECT 1 FROM admin_marketing_contacts
                   WHERE phone_e164=$1 AND consent_status='OPTED_OUT')",
    )
    .bind(&body.phone)
    .fetch_one(&mut *tx)
    .await?;
    if opted_out {
        return Err(AppError::Forbidden("Recipient has opted out".into()));
    }
    let existing: Option<(bool,)> = sqlx::query_as(
        "SELECT confirmed_at IS NOT NULL FROM plant_acquisition_invites WHERE plant_key=$1",
    )
    .bind(&key)
    .fetch_optional(&mut *tx)
    .await?;
    match existing {
        Some((true,)) => {
            return Err(AppError::Conflict("Invitation already confirmed".into()));
        }
        Some((false,)) if !body.resume => {
            return Err(AppError::Conflict(
                "Invitation already prepared. Review the record before resuming".into(),
            ));
        }
        Some((false,)) => {}
        None => {
            sqlx::query(
                "INSERT INTO plant_acquisition_invites(plant_key,plant_label,created_by)
                 VALUES($1,$2,$3)",
            )
            .bind(&key)
            .bind(&label)
            .bind(admin.user_id)
            .execute(&mut *tx)
            .await?;
        }
    }
    sqlx::query(
        "INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
         VALUES($1,'marketing.plant_invite.prepared','plant_invitation',$2,$3)",
    )
    .bind(admin.user_id)
    .bind(audit_resource_id(&key))
    .bind(json!({"plant_key":key,"consent_confirmed":true,"channel":"manual_whatsapp","resumed":existing.is_some()}))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"success":true,"key":key,"status":"prepared"})))
}

pub async fn confirm(
    State(state): State<AppState>,
    admin: WebAdmin,
    Path(key): Path<String>,
) -> Result<Json<Value>, AppError> {
    authorize(&admin)?;
    validate_key(&key)?;
    let mut tx = state.db.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 941))")
        .bind(&key)
        .execute(&mut *tx)
        .await?;
    let changed = sqlx::query(
        "UPDATE plant_acquisition_invites SET confirmed_at=NOW(),confirmed_by=$2
         WHERE plant_key=$1 AND confirmed_at IS NULL",
    )
    .bind(&key)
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
         VALUES($1,'marketing.plant_invite.manual_confirmation','plant_invitation',$2,$3)",
    )
    .bind(admin.user_id)
    .bind(audit_resource_id(&key))
    .bind(json!({"plant_key":key,"provider_verified":false}))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"success":true,"status":"confirmed"})))
}

#[derive(Deserialize)]
pub struct ReportFilter {
    key: Option<String>,
    offset: Option<i64>,
}

pub async fn report(
    State(state): State<AppState>,
    admin: WebAdmin,
    Query(filter): Query<ReportFilter>,
) -> Result<Json<Value>, AppError> {
    authorize(&admin)?;
    if let Some(key) = filter.key.as_deref() {
        validate_key(key)?;
    }
    let offset = filter.offset.unwrap_or(0);
    if !(0..=10000).contains(&offset) {
        return Err(AppError::BadRequest("Invalid report offset".into()));
    }
    let totals: Value = sqlx::query_scalar(
        "SELECT jsonb_build_object('total',COUNT(*),
          'confirmed',COUNT(*) FILTER (WHERE confirmed_at IS NOT NULL),
          'prepared',COUNT(*) FILTER (WHERE confirmed_at IS NULL))
         FROM plant_acquisition_invites",
    )
    .fetch_one(&state.db)
    .await?;
    let mut items: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('key',plant_key,'name',plant_label,
          'status',CASE WHEN confirmed_at IS NULL THEN 'prepared' ELSE 'confirmed' END,
          'at',COALESCE(confirmed_at,created_at))
         FROM plant_acquisition_invites
         WHERE ($1::text IS NULL OR plant_key=$1)
         ORDER BY created_at DESC,plant_key LIMIT 51 OFFSET $2",
    )
    .bind(filter.key.as_deref())
    .bind(offset)
    .fetch_all(&state.db)
    .await?;
    let has_more = items.len() > 50;
    items.truncate(50);
    Ok(Json(
        json!({"totals":totals,"items":items,"has_more":has_more}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_manual_invite_identifiers() {
        assert!(validate_key("place:ChIJ_test-1").is_ok());
        assert!(validate_key("plant:00000000-0000-0000-0000-000000000001").is_ok());
        assert!(validate_key("place:https://maps.app.goo.gl/test").is_err());
        assert!(valid_phone("+919876543210"));
        assert!(!valid_phone("9876543210"));
    }
}
