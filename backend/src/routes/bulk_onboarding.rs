//! Preview and commit the same bounded file against the ordinary onboarding rules.
use super::{control_center_routes, plant_onboarding, staff_lifecycle};
use crate::{auth::control_center::WebAdmin, error::AppError, state::AppState};
use axum::{
    extract::{Path, State},
    http::HeaderMap,
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::{Acquire, Postgres, Transaction};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportFile {
    rows: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum ImportRow {
    Plant(plant_onboarding::AdminOnboarding),
    Staff {
        plant_id: Uuid,
        email: String,
        full_name: String,
        role: String,
        reason: String,
    },
}

fn checked_digest(file: &ImportFile) -> Result<Vec<u8>, AppError> {
    if !(1..=20).contains(&file.rows.len()) {
        return Err(AppError::BadRequest("Upload between 1 and 20 rows".into()));
    }
    Ok(Sha256::digest(Value::Array(file.rows.clone()).to_string()).to_vec())
}

fn authorize(admin: &WebAdmin) -> Result<(), AppError> {
    admin.require("plant.view")?;
    admin.require("user.view")?;
    admin.require("plant_owners.manage")
}

async fn apply_row(
    state: &AppState,
    admin: &WebAdmin,
    headers: &HeaderMap,
    tx: &mut Transaction<'_, Postgres>,
    raw: Value,
) -> Result<(), AppError> {
    let row: ImportRow = serde_json::from_value(raw)
        .map_err(|_| AppError::BadRequest("Row has missing or invalid fields".into()))?;
    match row {
        ImportRow::Plant(body) => {
            if body.place_id.is_some() {
                return Err(AppError::BadRequest(
                    "Use the individual Google Maps onboarding flow for Google listings".into(),
                ));
            }
            let Json(_) =
                plant_onboarding::admin_onboard_in_tx(state, admin, headers, body, tx).await?;
        }
        ImportRow::Staff {
            plant_id,
            email,
            full_name,
            role,
            reason,
        } => {
            let Json(_) = staff_lifecycle::invite_in_tx(
                tx,
                &admin.user,
                plant_id,
                staff_lifecycle::Invitation {
                    email,
                    full_name,
                    role,
                    reason,
                },
                Some(headers),
            )
            .await?;
        }
    }
    Ok(())
}

async fn process_rows(
    state: &AppState,
    admin: &WebAdmin,
    headers: &HeaderMap,
    tx: &mut Transaction<'_, Postgres>,
    rows: Vec<Value>,
    preview: Option<&[Value]>,
) -> Result<Vec<Value>, AppError> {
    let mut results = Vec::with_capacity(rows.len());
    for (index, raw) in rows.into_iter().enumerate() {
        if let Some(preview) = preview {
            let row = &preview[index];
            if row["status"] != "READY" {
                results.push(row.clone());
                continue;
            }
        }
        let mut savepoint = tx.begin().await?;
        let outcome = apply_row(state, admin, headers, &mut savepoint, raw).await;
        let line = index + 2;
        match outcome {
            Ok(()) => {
                savepoint.commit().await?;
                let status = if preview.is_some() {
                    "COMMITTED"
                } else {
                    "READY"
                };
                results.push(json!({"row":line,"status":status}));
            }
            Err(error) => {
                savepoint.rollback().await?;
                let message = match error {
                    AppError::BadRequest(message)
                    | AppError::Conflict(message)
                    | AppError::NotFound(message) => message,
                    // Constraint races are normal if an individual registration
                    // commits between the preview and the approved import.
                    AppError::DatabaseError(ref error)
                        if error
                            .as_database_error()
                            .is_some_and(|e| e.is_unique_violation()) =>
                    {
                        "A matching record already exists".into()
                    }
                    other => return Err(other),
                };
                results.push(json!({"row":line,"status":"REJECTED","message":message}));
            }
        }
    }
    Ok(results)
}

#[derive(sqlx::FromRow)]
struct ImportRecord {
    id: Uuid,
    digest: Vec<u8>,
    preview: Value,
    result: Option<Value>,
    cancelled: bool,
}

impl ImportRecord {
    fn response(self) -> Json<Value> {
        let status = if self.cancelled {
            "CANCELLED"
        } else if self.result.is_some() {
            "COMPLETED"
        } else {
            "PREVIEWED"
        };
        Json(json!({"id":self.id,"status":status,"rows":self.result.unwrap_or(self.preview)}))
    }
}

pub async fn preview(
    State(state): State<AppState>,
    admin: WebAdmin,
    headers: HeaderMap,
    Json(file): Json<ImportFile>,
) -> Result<Json<Value>, AppError> {
    authorize(&admin)?;
    let digest = checked_digest(&file)?;
    let mut tx = state.db.begin().await?;
    control_center_routes::require_recent_step_up_using(&mut *tx, &admin, &headers).await?;
    // Imports acquire record locks in file order. Serialize imports with each
    // other so differing row order cannot deadlock concurrent batches.
    sqlx::query("SELECT pg_advisory_xact_lock(1200, 741)")
        .execute(&mut *tx)
        .await?;
    if let Some(existing) = sqlx::query_as::<_, ImportRecord>(
        "SELECT id,digest,preview,result,cancelled_at IS NOT NULL AS cancelled FROM control_center_onboarding_imports
         WHERE admin_id=$1 AND digest=$2 AND committed_at IS NOT NULL",
    )
    .bind(admin.user_id)
    .bind(&digest)
    .fetch_optional(&mut *tx)
    .await?
    {
        return Ok(existing.response());
    }
    let mut dry_run = tx.begin().await?;
    let rows = process_rows(&state, &admin, &headers, &mut dry_run, file.rows, None).await?;
    dry_run.rollback().await?;
    let saved = sqlx::query_as::<_, ImportRecord>(
        "INSERT INTO control_center_onboarding_imports(admin_id,digest,preview) VALUES($1,$2,$3)
         ON CONFLICT(admin_id,digest) WHERE cancelled_at IS NULL DO UPDATE
             SET id=EXCLUDED.id,preview=EXCLUDED.preview,created_at=NOW()
         RETURNING id,digest,preview,result,cancelled_at IS NOT NULL AS cancelled",
    )
    .bind(admin.user_id)
    .bind(digest)
    .bind(json!(rows))
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(saved.response())
}

pub async fn status(
    State(state): State<AppState>,
    admin: WebAdmin,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, AppError> {
    authorize(&admin)?;
    sqlx::query_as::<_, ImportRecord>(
        "SELECT id,digest,preview,result,cancelled_at IS NOT NULL AS cancelled FROM control_center_onboarding_imports
         WHERE id=$1 AND admin_id=$2",
    )
    .bind(id)
    .bind(admin.user_id)
    .fetch_optional(&state.db)
    .await?
    .map(ImportRecord::response)
    .ok_or_else(|| AppError::NotFound("Import not found".into()))
}

pub async fn commit(
    State(state): State<AppState>,
    admin: WebAdmin,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(file): Json<ImportFile>,
) -> Result<Json<Value>, AppError> {
    authorize(&admin)?;
    let digest = checked_digest(&file)?;
    let mut tx = state.db.begin().await?;
    control_center_routes::require_recent_step_up_using(&mut *tx, &admin, &headers).await?;
    sqlx::query("SELECT pg_advisory_xact_lock(1200, 741)")
        .execute(&mut *tx)
        .await?;
    let mut record = sqlx::query_as::<_, ImportRecord>(
        "SELECT id,digest,preview,result,cancelled_at IS NOT NULL AS cancelled FROM control_center_onboarding_imports
         WHERE id=$1 AND admin_id=$2 FOR UPDATE",
    )
    .bind(id)
    .bind(admin.user_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::NotFound("Import not found".into()))?;
    if record.digest != digest {
        return Err(AppError::Conflict(
            "Upload the file used for this preview".into(),
        ));
    }
    if record.cancelled {
        return Err(AppError::Conflict("Import was cancelled".into()));
    }
    if record.result.is_some() {
        return Ok(record.response());
    }
    let preview = record
        .preview
        .as_array()
        .filter(|rows| rows.len() == file.rows.len())
        .ok_or_else(|| AppError::InternalError("Invalid saved import preview".into()))?;
    let rows = process_rows(&state, &admin, &headers, &mut tx, file.rows, Some(preview)).await?;
    let completed = rows.iter().filter(|r| r["status"] == "COMMITTED").count();
    let result = json!(rows);
    sqlx::query(
        "UPDATE control_center_onboarding_imports SET result=$2,committed_at=NOW() WHERE id=$1",
    )
    .bind(id)
    .bind(&result)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
         VALUES($1,'control_center.onboarding_import.commit','onboarding_import',$2,$3)",
    )
    .bind(admin.user_id)
    .bind(id.to_string())
    .bind(json!({"committed":completed,"rejected":rows.len()-completed}))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    record.result = Some(result);
    Ok(record.response())
}

pub async fn cancel(
    State(state): State<AppState>,
    admin: WebAdmin,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, AppError> {
    authorize(&admin)?;
    let mut tx = state.db.begin().await?;
    control_center_routes::require_recent_step_up_using(&mut *tx, &admin, &headers).await?;
    sqlx::query("SELECT pg_advisory_xact_lock(1200, 741)")
        .execute(&mut *tx)
        .await?;
    let mut record = sqlx::query_as::<_, ImportRecord>(
        "SELECT id,digest,preview,result,cancelled_at IS NOT NULL AS cancelled
         FROM control_center_onboarding_imports WHERE id=$1 AND admin_id=$2 FOR UPDATE",
    )
    .bind(id)
    .bind(admin.user_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::NotFound("Import not found".into()))?;
    if record.result.is_some() {
        return Err(AppError::Conflict("Import already completed".into()));
    }
    if !record.cancelled {
        sqlx::query("UPDATE control_center_onboarding_imports SET cancelled_at=NOW() WHERE id=$1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO audit_logs(user_id,action,resource_type,resource_id)
             VALUES($1,'control_center.onboarding_import.cancel','onboarding_import',$2)",
        )
        .bind(admin.user_id)
        .bind(id.to_string())
        .execute(&mut *tx)
        .await?;
        record.cancelled = true;
    }
    tx.commit().await?;
    Ok(record.response())
}
