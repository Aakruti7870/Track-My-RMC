//! IS 4926:2003 2-hour concrete transit setting-time risk monitor for active loads.
use crate::{
    auth::{control_center::WebAdmin, middleware::check_role, AuthUser},
    error::AppError,
    state::AppState,
};
use axum::{
    extract::{Path, State},
    Json,
};
use serde_json::{json, Value};
use uuid::Uuid;

pub const IS4926_LIMIT_MINUTES: i64 = 120;

pub(crate) fn classify_transit_risk(elapsed_minutes: i64) -> (&'static str, &'static str) {
    if elapsed_minutes >= 100 {
        (
            "CRITICAL",
            "Approaching IS 4926 2-hour discharge limit; perform immediate slump check and prioritize discharge",
        )
    } else if elapsed_minutes >= 75 {
        (
            "HIGH_RISK",
            "Over 75 minutes since batching; coordinate site pump priority or retarder guidance",
        )
    } else if elapsed_minutes >= 60 {
        (
            "WATCH",
            "Over 60 minutes in transit; monitor live mixer ETA closely",
        )
    } else {
        ("NORMAL", "Within standard IS 4926 fresh concrete window")
    }
}

/// Plant-scoped live IS 4926 transit risk feed for owners and operations staff.
pub async fn plant_transit_risk(
    State(state): State<AppState>,
    user: AuthUser,
    Path(plant_id): Path<Uuid>,
) -> Result<Json<Value>, AppError> {
    check_role(
        &user,
        &["owner", "plant_owner", "dispatcher", "supervisor", "admin"],
    )?;
    let authorized: bool = sqlx::query_scalar(
        "SELECT EXISTS(
             SELECT 1 FROM rmc_plants p
             WHERE p.id = $1 AND p.is_active = TRUE
               AND (
                   p.owner_id = $2
                   OR EXISTS(
                       SELECT 1 FROM plant_staff ps
                       WHERE ps.plant_id = p.id AND ps.user_id = $2 AND ps.is_active = TRUE
                   )
               )
         )",
    )
    .bind(plant_id)
    .bind(user.user_id)
    .fetch_one(&state.db)
    .await?;
    if !authorized {
        return Err(AppError::Forbidden(
            "Plant operations access required".into(),
        ));
    }
    let rows = fetch_active_loads(&state, Some(plant_id)).await?;
    Ok(Json(build_response(rows)))
}

/// Central Admin cross-plant IS 4926 transit risk feed.
pub async fn admin_transit_risk(
    State(state): State<AppState>,
    admin: WebAdmin,
) -> Result<Json<Value>, AppError> {
    admin.require("order.view")?;
    let rows = fetch_active_loads(&state, None).await?;
    Ok(Json(build_response(rows)))
}

#[derive(sqlx::FromRow)]
struct ActiveLoadRow {
    load_id: Uuid,
    order_number: String,
    plant_name: String,
    concrete_grade: String,
    quantity_m3: f64,
    status: String,
    tm_number: Option<String>,
    elapsed_minutes: i64,
}

async fn fetch_active_loads(
    state: &AppState,
    plant_id: Option<Uuid>,
) -> Result<Vec<ActiveLoadRow>, AppError> {
    let rows = sqlx::query_as::<_, ActiveLoadRow>(
        "SELECT l.id AS load_id,
                o.order_number,
                p.name AS plant_name,
                o.concrete_grade,
                l.quantity_m3::DOUBLE PRECISION AS quantity_m3,
                l.status,
                m.registration_number AS tm_number,
                GREATEST(
                    0,
                    FLOOR(
                        EXTRACT(EPOCH FROM (NOW() - COALESCE(c.batch_time, l.dispatched_at, l.created_at))) / 60.0
                    )::BIGINT
                ) AS elapsed_minutes
         FROM order_loads l
         JOIN orders o ON o.id = l.order_id
         JOIN rmc_plants p ON p.id = o.plant_id
         LEFT JOIN transit_mixers m ON m.id = l.mixer_id
         LEFT JOIN challans c ON c.load_id = l.id
         WHERE l.status IN ('dispatched', 'en_route', 'arrived', 'pouring')
           AND ($1::UUID IS NULL OR o.plant_id = $1)
         ORDER BY elapsed_minutes DESC
         LIMIT 100",
    )
    .bind(plant_id)
    .fetch_all(&state.db)
    .await?;
    Ok(rows)
}

fn build_response(rows: Vec<ActiveLoadRow>) -> Value {
    let mut critical = 0usize;
    let mut high_risk = 0usize;
    let mut watch = 0usize;
    let items: Vec<Value> = rows
        .into_iter()
        .map(|row| {
            let (risk_level, recommendation) = classify_transit_risk(row.elapsed_minutes);
            match risk_level {
                "CRITICAL" => critical += 1,
                "HIGH_RISK" => high_risk += 1,
                "WATCH" => watch += 1,
                _ => {}
            }
            let remaining = (IS4926_LIMIT_MINUTES - row.elapsed_minutes).max(0);
            json!({
                "load_id": row.load_id,
                "order_number": row.order_number,
                "plant_name": row.plant_name,
                "grade": row.concrete_grade,
                "quantity_m3": row.quantity_m3,
                "status": row.status,
                "tm_number": row.tm_number,
                "elapsed_minutes": row.elapsed_minutes,
                "remaining_is4926_minutes": remaining,
                "risk_level": risk_level,
                "recommendation": recommendation,
            })
        })
        .collect();
    json!({
        "standard": "IS 4926:2003",
        "discharge_limit_minutes": IS4926_LIMIT_MINUTES,
        "summary": {
            "active_loads": items.len(),
            "critical": critical,
            "high_risk": high_risk,
            "watch": watch,
        },
        "loads": items,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is4926_thresholds_classify_transit_risk_accurately() {
        assert_eq!(classify_transit_risk(0).0, "NORMAL");
        assert_eq!(classify_transit_risk(59).0, "NORMAL");
        assert_eq!(classify_transit_risk(60).0, "WATCH");
        assert_eq!(classify_transit_risk(74).0, "WATCH");
        assert_eq!(classify_transit_risk(75).0, "HIGH_RISK");
        assert_eq!(classify_transit_risk(99).0, "HIGH_RISK");
        assert_eq!(classify_transit_risk(100).0, "CRITICAL");
        assert_eq!(classify_transit_risk(135).0, "CRITICAL");
    }
}
