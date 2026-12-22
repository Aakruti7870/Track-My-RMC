//! Commissioned, read-only industrial gateway. No control or financial posting.
use super::control_center_routes::require_recent_step_up_using;
use crate::{auth::control_center::WebAdmin, error::AppError, state::AppState};
use axum::{
    extract::{Path, State},
    http::{header::AUTHORIZATION, HeaderMap},
    Json,
};
use chrono::{DateTime, Duration, Utc};
use rand::{rngs::OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Transaction};
use subtle::ConstantTimeEq;
use uuid::Uuid;

type Reply = Result<Json<Value>, AppError>;

fn runtime_allowed(environment: &str, enabled: bool) -> bool {
    matches!(environment, "test" | "staging" | "development")
        || (environment == "production" && enabled)
}

fn runtime(state: &AppState) -> Result<(), AppError> {
    let enabled = std::env::var("INDUSTRIAL_READ_ONLY_PILOT_ENABLED").as_deref() == Ok("true");
    if !runtime_allowed(&state.config.environment, enabled) {
        return Err(AppError::Forbidden(
            "Industrial pilot runtime unavailable".into(),
        ));
    }
    Ok(())
}

fn source_allowed(environment: &str, mode: &str) -> bool {
    mode == "PILOT" || (environment != "production" && mode == "SIMULATED")
}

fn bad() -> AppError {
    AppError::BadRequest("Invalid industrial event or profile".into())
}

fn unauthorized() -> AppError {
    AppError::Unauthorized("Invalid or inactive device".into())
}

fn clean(value: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&value.trim().chars().count()) && !value.chars().any(char::is_control)
}

// Strict nonnegative decimal strings, canonical kg/L inputs only.
fn decimal(value: &str) -> Option<bigdecimal::BigDecimal> {
    let mut parts = value.split('.');
    let whole = parts.next()?;
    if whole.is_empty() || whole.len() > 9 || !whole.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if let Some(fraction) = parts.next() {
        if fraction.is_empty()
            || fraction.len() > 6
            || !fraction.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
    }
    if parts.next().is_some() {
        return None;
    }
    value.parse().ok()
}

fn admin_permissions(admin: &WebAdmin) -> Result<(), AppError> {
    admin.require("plant.view")?;
    admin.require("automation.manage")
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    category: String,
    model: String,
    firmware: String,
    interface_name: String,
    source_mode: String,
    reason: String,
}

pub async fn list(
    State(state): State<AppState>,
    admin: WebAdmin,
    Path(plant): Path<Uuid>,
) -> Reply {
    admin_permissions(&admin)?;
    let rows: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',d.id,'category',d.category,'model',d.model,
           'firmware',d.firmware,'interface_name',d.interface_name,'source_mode',d.source_mode,
           'expires_at',d.expires_at,'revoked_at',d.revoked_at,
           'eligible',d.revoked_at IS NULL AND d.expires_at>now() AND r.status='APPROVED'
              AND p.is_active AND r.owner_id=p.owner_id AND r.revision=d.commissioning_revision)
         FROM industrial_devices d JOIN plant_integration_requests r
           ON r.plant_id=d.plant_id AND r.category=d.category
         JOIN rmc_plants p ON p.id=d.plant_id WHERE d.plant_id=$1
         ORDER BY d.created_at DESC LIMIT 100",
    )
    .bind(plant)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(
        json!({"devices":rows,"pilot_runtime":runtime(&state).is_ok(),
            "pilot_only":state.config.environment == "production"}),
    ))
}

async fn audit(
    tx: &mut Transaction<'_, Postgres>,
    admin: &WebAdmin,
    plant: Uuid,
    device: Uuid,
    action: &str,
    reason: &str,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
         VALUES($1,$2,'industrial_device',$3,$4)",
    )
    .bind(admin.user_id)
    .bind(action)
    .bind(device.to_string())
    .bind(json!({"plant_id":plant,"reason":reason}))
    .execute(&mut **tx)
    .await?;
    Ok(())
}

pub async fn enroll(
    State(state): State<AppState>,
    admin: WebAdmin,
    headers: HeaderMap,
    Path(plant): Path<Uuid>,
    Json(body): Json<Profile>,
) -> Reply {
    runtime(&state)?;
    admin_permissions(&admin)?;
    if !matches!(
        body.category.as_str(),
        "batch" | "weighbridge" | "accounting"
    ) || !source_allowed(&state.config.environment, &body.source_mode)
        || !clean(&body.model, 1, 100)
        || !clean(&body.firmware, 1, 100)
        || !clean(&body.interface_name, 1, 100)
        || !clean(&body.reason, 10, 500)
    {
        return Err(bad());
    }
    let mut tx = state.db.begin().await?;
    require_recent_step_up_using(&mut *tx, &admin, &headers).await?;
    let owner: Uuid = sqlx::query_scalar(
        "SELECT owner_id FROM rmc_plants WHERE id=$1 AND is_active AND owner_id IS NOT NULL FOR UPDATE",
    )
    .bind(plant)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::Forbidden("Active owner required".into()))?;
    let revision: i32 = sqlx::query_scalar(
        "SELECT revision FROM plant_integration_requests
         WHERE plant_id=$1 AND category=$2 AND owner_id=$3 AND status='APPROVED' FOR SHARE",
    )
    .bind(plant)
    .bind(&body.category)
    .bind(owner)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::Forbidden("Commissioning approval required".into()))?;
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM industrial_devices WHERE plant_id=$1
         AND revoked_at IS NULL AND expires_at>now()",
    )
    .bind(plant)
    .fetch_one(&mut *tx)
    .await?;
    if count >= 20 {
        return Err(AppError::Conflict("Device limit reached".into()));
    }
    let device = Uuid::new_v4();
    let mut secret = [0u8; 32];
    OsRng.fill_bytes(&mut secret);
    let token = hex::encode(secret);
    let digest = Sha256::digest(token.as_bytes()).to_vec();
    sqlx::query(
        "INSERT INTO industrial_devices(id,plant_id,category,commissioning_revision,model,
         firmware,interface_name,source_mode,credential_digest,created_by,expires_at)
         VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,clock_timestamp()+interval '30 days')",
    )
    .bind(device)
    .bind(plant)
    .bind(&body.category)
    .bind(revision)
    .bind(body.model.trim())
    .bind(body.firmware.trim())
    .bind(body.interface_name.trim())
    .bind(&body.source_mode)
    .bind(digest)
    .bind(admin.user_id)
    .execute(&mut *tx)
    .await?;
    audit(
        &mut tx,
        &admin,
        plant,
        device,
        "industrial.device.enroll",
        body.reason.trim(),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(
        json!({"device_id":device,"credential":token,"expires_in_days":30}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Revoke {
    reason: String,
}

pub async fn revoke(
    State(state): State<AppState>,
    admin: WebAdmin,
    headers: HeaderMap,
    Path((plant, device)): Path<(Uuid, Uuid)>,
    Json(body): Json<Revoke>,
) -> Reply {
    admin_permissions(&admin)?;
    if !clean(&body.reason, 10, 500) {
        return Err(bad());
    }
    let mut tx = state.db.begin().await?;
    require_recent_step_up_using(&mut *tx, &admin, &headers).await?;
    let result = sqlx::query(
        "UPDATE industrial_devices SET revoked_at=clock_timestamp()
         WHERE id=$1 AND plant_id=$2 AND revoked_at IS NULL",
    )
    .bind(device)
    .bind(plant)
    .execute(&mut *tx)
    .await?;
    if result.rows_affected() != 1 {
        return Err(AppError::Conflict(
            "Device missing or already revoked".into(),
        ));
    }
    audit(
        &mut tx,
        &admin,
        plant,
        device,
        "industrial.device.revoke",
        body.reason.trim(),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"revoked":true})))
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Measurement {
    code: String,
    unit: String,
    quantity: String,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Payload {
    Batch {
        batch_id: Option<Uuid>,
        materials: Vec<Measurement>,
    },
    Weighbridge {
        slip_reference: String,
        gross_kg: String,
        tare_kg: String,
    },
    AccountingPreview {
        reference: String,
        amount_minor: u64,
    },
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    event_id: Uuid,
    observed_at: DateTime<Utc>,
    payload: Payload,
}

fn material_unit(code: &str) -> Option<&'static str> {
    match code {
        "cement" | "flyash" | "c_sand" | "sand" | "aggregate_10mm" | "aggregate_20mm"
        | "admixture" => Some("kg"),
        "water" => Some("litre"),
        _ => None,
    }
}

fn validate(
    payload: &Payload,
    mode: &str,
    category: &str,
) -> Result<(&'static str, Option<Uuid>), AppError> {
    match payload {
        Payload::Batch {
            batch_id,
            materials,
        } if category == "batch" => {
            if batch_id.is_some() != (mode == "PILOT")
                || materials.is_empty()
                || materials.len() > 8
            {
                return Err(bad());
            }
            let mut seen = std::collections::HashSet::new();
            for m in materials {
                if material_unit(&m.code) != Some(m.unit.as_str())
                    || decimal(&m.quantity).is_none()
                    || !seen.insert(&m.code)
                {
                    return Err(bad());
                }
            }
            Ok(("batch", *batch_id))
        }
        Payload::Weighbridge {
            slip_reference,
            gross_kg,
            tare_kg,
        } if category == "weighbridge" => {
            if !clean(slip_reference, 1, 100)
                || decimal(gross_kg)
                    .zip(decimal(tare_kg))
                    .is_none_or(|(g, t)| g < t)
            {
                return Err(bad());
            }
            Ok(("weighbridge", None))
        }
        Payload::AccountingPreview {
            reference,
            amount_minor,
        } if category == "accounting" => {
            if !clean(reference, 1, 100) || *amount_minor == 0 || *amount_minor > 100_000_000 {
                return Err(bad());
            }
            Ok(("accounting_preview", None))
        }
        _ => Err(bad()),
    }
}

#[derive(sqlx::FromRow)]
struct Device {
    category: String,
    source_mode: String,
    credential_digest: Vec<u8>,
}

pub async fn ingest(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(device): Path<Uuid>,
    Json(event): Json<Event>,
) -> Reply {
    runtime(&state)?;
    let token = headers
        .get(AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.strip_prefix("Bearer "))
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(unauthorized)?;
    let digest = Sha256::digest(token.as_bytes()).to_vec();
    let mut tx = state.db.begin().await?;
    // Lock plant, commissioning request, then device in the same order as enrollment.
    let plant: Uuid = sqlx::query_scalar(
        "SELECT p.id FROM industrial_devices d JOIN rmc_plants p ON p.id=d.plant_id
         WHERE d.id=$1 AND p.is_active FOR SHARE OF p",
    )
    .bind(device)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(unauthorized)?;
    let profile: Device = sqlx::query_as(
        "SELECT d.category,d.source_mode,d.credential_digest
         FROM industrial_devices d JOIN plant_integration_requests r
          ON r.plant_id=d.plant_id AND r.category=d.category
         JOIN rmc_plants p ON p.id=d.plant_id
         WHERE d.id=$1 AND d.plant_id=$2 AND d.revoked_at IS NULL AND d.expires_at>now()
          AND r.status='APPROVED' AND r.revision=d.commissioning_revision AND r.owner_id=p.owner_id
         FOR SHARE OF r FOR UPDATE OF d",
    )
    .bind(device)
    .bind(plant)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(unauthorized)?;
    if !bool::from(
        profile
            .credential_digest
            .as_slice()
            .ct_eq(digest.as_slice()),
    ) {
        return Err(unauthorized());
    }
    if !source_allowed(&state.config.environment, &profile.source_mode) {
        return Err(unauthorized());
    }
    let (kind, batch) = validate(&event.payload, &profile.source_mode, &profile.category)?;
    let envelope = serde_json::to_value(&event).map_err(|_| bad())?;
    let prior: Option<Value> = sqlx::query_scalar(
        "SELECT envelope FROM industrial_observations WHERE device_id=$1 AND event_id=$2",
    )
    .bind(device)
    .bind(event.event_id)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(prior) = prior {
        if prior != envelope {
            return Err(AppError::Conflict("Event identity already used".into()));
        }
        tx.commit().await?;
        return Ok(Json(json!({"accepted":true,"duplicate":true})));
    }
    let now = Utc::now();
    if event.observed_at < now - Duration::days(7) || event.observed_at > now + Duration::minutes(5)
    {
        return Err(bad());
    }
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM industrial_observations WHERE device_id=$1
         AND received_at>=now()-interval '1 minute'",
    )
    .bind(device)
    .fetch_one(&mut *tx)
    .await?;
    if count >= 120 {
        return Err(AppError::RateLimited(
            "Device ingestion limit reached".into(),
        ));
    }
    if let Some(batch_id) = batch {
        let valid: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM production_batches WHERE id=$1 AND plant_id=$2
             AND created_at BETWEEN $3::timestamptz-interval '1 day' AND $3::timestamptz+interval '1 day')",
        )
        .bind(batch_id)
        .bind(plant)
        .bind(event.observed_at)
        .fetch_one(&mut *tx)
        .await?;
        if !valid {
            return Err(AppError::BadRequest(
                "Batch not in device scope or time window".into(),
            ));
        }
    }
    let inserted = sqlx::query(
        "INSERT INTO industrial_observations(device_id,event_id,plant_id,kind,source_mode,batch_id,observed_at,envelope)
         VALUES($1,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT DO NOTHING",
    )
    .bind(device)
    .bind(event.event_id)
    .bind(plant)
    .bind(kind)
    .bind(&profile.source_mode)
    .bind(batch)
    .bind(event.observed_at)
    .bind(envelope)
    .execute(&mut *tx)
    .await?;
    if inserted.rows_affected() != 1 {
        return Err(AppError::Conflict(
            "Batch observation already recorded".into(),
        ));
    }
    tx.commit().await?;
    Ok(Json(json!({"accepted":true,"duplicate":false})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn production_pilot_requires_switch_and_rejects_simulation() {
        assert!(!runtime_allowed("production", false));
        assert!(runtime_allowed("production", true));
        assert!(!runtime_allowed("unknown", true));
        assert!(!source_allowed("production", "SIMULATED"));
        assert!(!source_allowed("production", "CONTROL"));
        assert!(source_allowed("production", "PILOT"));
        assert!(runtime_allowed("staging", false));
        assert!(source_allowed("staging", "SIMULATED"));
    }

    #[test]
    fn decimal_and_unit_validation() {
        for value in [
            "NaN",
            "-1",
            "1e3",
            "",
            "1000000000",
            "1.1234567",
            "1.",
            ".1",
        ] {
            assert!(decimal(value).is_none());
        }
        assert!(decimal("0").is_some());
        assert!(decimal("301.125").is_some());
        assert_eq!(material_unit("water"), Some("litre"));
        assert_eq!(material_unit("cement"), Some("kg"));
    }

    #[test]
    fn synthetic_cannot_attach_to_batch() {
        let payload = Payload::Batch {
            batch_id: Some(Uuid::new_v4()),
            materials: vec![Measurement {
                code: "cement".into(),
                unit: "kg".into(),
                quantity: "301".into(),
            }],
        };
        assert!(validate(&payload, "SIMULATED", "batch").is_err());
        assert!(validate(&payload, "PILOT", "weighbridge").is_err());
        assert!(validate(&payload, "PILOT", "batch").is_ok());
    }
}
