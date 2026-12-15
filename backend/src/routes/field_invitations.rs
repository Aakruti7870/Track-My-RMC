//! Manual WhatsApp handoff accounting. No Meta send, recipient phone storage, or
//! claim of delivery. Privileged visibility mutations remain in admin_governance.
use crate::{auth::control_center::WebAdmin, error::AppError, state::AppState};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordInvitation {
    plant_id: Option<Uuid>,
    place_id: Option<String>,
    phone: String,
    confirmed_consent: bool,
}

fn valid_place_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 256
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn valid_phone(value: &str) -> bool {
    let Some(digits) = value.strip_prefix('+') else {
        return false;
    };
    (10..=15).contains(&digits.len())
        && !digits.starts_with('0')
        && digits.bytes().all(|b| b.is_ascii_digit())
}

pub async fn record(
    State(state): State<AppState>,
    admin: WebAdmin,
    Json(body): Json<RecordInvitation>,
) -> Result<Json<Value>, AppError> {
    admin.require("plant.view")?;
    admin.require("support.manage")?;
    if !body.confirmed_consent || !valid_phone(&body.phone) {
        return Err(AppError::BadRequest(
            "Confirmed contact consent and valid international number required".into(),
        ));
    }
    let mut tx = state.db.begin().await?;
    let key = match (body.plant_id, body.place_id.as_deref()) {
        (Some(id), None) => {
            let place: Option<String> =
                sqlx::query_scalar("SELECT google_place_id FROM rmc_plants WHERE id=$1")
                    .bind(id)
                    .fetch_optional(&mut *tx)
                    .await?
                    .ok_or_else(|| AppError::NotFound("Plant not found".into()))?;
            match place {
                Some(place) if valid_place_id(&place) => format!("google:{place}"),
                _ => format!("plant:{id}"),
            }
        }
        (None, Some(place)) if valid_place_id(place) => format!("google:{place}"),
        _ => {
            return Err(AppError::BadRequest(
                "Select exactly one plant identity".into(),
            ))
        }
    };
    let opted_out: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM whatsapp_marketing_opt_outs WHERE phone_e164=$1)
         OR EXISTS(SELECT 1 FROM admin_marketing_contacts WHERE phone_e164=$1 AND consent_status='OPTED_OUT')",
    )
    .bind(&body.phone)
    .fetch_one(&mut *tx)
    .await?;
    if opted_out {
        return Err(AppError::Forbidden("Recipient opted out".into()));
    }
    // Serialize the per-plant sequence across devices.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
        .bind(&key)
        .execute(&mut *tx)
        .await?;
    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM central_field_invitations WHERE plant_key=$1")
            .bind(&key)
            .fetch_one(&mut *tx)
            .await?;
    if count >= 8 {
        return Err(AppError::BadRequest(
            "Eight invitation attempts already recorded".into(),
        ));
    }
    sqlx::query(
        "INSERT INTO central_field_invitations(plant_key,invitation_no,actor_id)
         VALUES($1,$2,$3)",
    )
    .bind(&key)
    .bind((count + 1) as i16)
    .bind(admin.user_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(
        json!({"invitation_no":count+1,"status":"HANDOFF_RECORDED"}),
    ))
}

#[derive(Deserialize)]
pub struct ReportPage {
    offset: Option<i64>,
}

pub async fn report(
    State(state): State<AppState>,
    admin: WebAdmin,
    Query(page): Query<ReportPage>,
) -> Result<Json<Value>, AppError> {
    admin.require("plant.view")?;
    admin.require("support.manage")?;
    let offset = page.offset.unwrap_or(0);
    if !(0..=10000).contains(&offset) {
        return Err(AppError::BadRequest("Invalid report offset".into()));
    }
    let mut rows: Vec<Value> = sqlx::query_scalar(
        "WITH grouped AS (
            SELECT plant_key, array_agg(created_at ORDER BY invitation_no) attempts,
                   max(created_at) latest
            FROM central_field_invitations GROUP BY plant_key
            ORDER BY latest DESC,plant_key LIMIT 51 OFFSET $1
         )
         SELECT jsonb_build_object('key',g.plant_key,'attempts',g.attempts,
           'plant_name',(SELECT p.name FROM rmc_plants p
               WHERE 'plant:' || p.id::text = g.plant_key OR 'google:' || p.google_place_id = g.plant_key
               ORDER BY p.updated_at DESC,p.id LIMIT 1))
         FROM grouped g ORDER BY g.latest DESC,g.plant_key",
    )
    .bind(offset)
    .fetch_all(&state.db)
    .await?;
    let has_more = rows.len() > 50;
    rows.truncate(50);
    Ok(Json(json!({"items":rows,"has_more":has_more})))
}

pub async fn google_visibility(
    State(state): State<AppState>,
    admin: WebAdmin,
    Path(place): Path<String>,
) -> Result<Json<Value>, AppError> {
    admin.require("plant.view")?;
    admin.require("plant_owners.manage")?;
    if !valid_place_id(&place) {
        return Err(AppError::BadRequest("Invalid Google Place ID".into()));
    }
    let blocked: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM google_plant_visibility_exclusions WHERE place_id=$1 AND NOT is_visible)",
    )
    .bind(place)
    .fetch_one(&state.db)
    .await?;
    Ok(Json(json!({"blocked":blocked})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_contact_and_place_ids() {
        assert!(valid_phone("+919876543210"));
        assert!(!valid_phone("9876543210"));
        assert!(!valid_phone("+91abc"));
        assert!(valid_place_id("ChIJ_example-1"));
        assert!(!valid_place_id("https://maps.app.goo.gl/example"));
        assert!(!valid_place_id(" "));
    }
}
