//! Read-only, plant-scoped collection contracts for the Expo StaffCollection screen.
//! Migrated from Tracking-project/backend/routers/staff.py. No implicit global admin access.

use crate::{auth::AuthUser, error::AppError, state::AppState};
use axum::{
    extract::{Path, State},
    Json,
};
use serde_json::{json, Value};
use sqlx::Row;

const SCOPE: &str = r#"
WITH scope AS (
    SELECT p.id FROM rmc_plants p
    WHERE p.is_active = TRUE
      AND (
        (p.owner_id = $1 AND $2 IN ('owner','plant_owner'))
        OR EXISTS (
          SELECT 1 FROM plant_staff ps
          WHERE ps.plant_id = p.id
            AND ps.user_id = $1
            AND ps.role = $2
            AND ps.is_active = TRUE
            AND ps.removed_at IS NULL
            AND ps.employment_status = 'ACTIVE'
        )
      )
)
"#;

/// No platform-wide directory or KYC profile is returned from a plant staff endpoint.
/// In particular, a legacy mobile 'admin' role does not grant Central Admin access.
fn collection_policy(kind: &str, role: &str) -> Option<(&'static str, &'static str)> {
    let owners = ["owner", "plant_owner", "admin"];
    let permits = match kind {
        "orders" => {
            owners.contains(&role)
                || [
                    "dispatcher",
                    "operator",
                    "supervisor",
                    "quality_engineer",
                    "fleet_manager",
                    "store_manager",
                    "accountant",
                ]
                .contains(&role)
        }
        "dispatch" => {
            owners.contains(&role) || ["dispatcher", "supervisor", "fleet_manager"].contains(&role)
        }
        "production" => {
            owners.contains(&role) || ["operator", "supervisor", "dispatcher"].contains(&role)
        }
        "quality" => owners.contains(&role) || ["quality_engineer", "supervisor"].contains(&role),
        "incidents" => {
            owners.contains(&role) || ["supervisor", "dispatcher", "fleet_manager"].contains(&role)
        }
        "fleet" => {
            owners.contains(&role)
                || ["dispatcher", "fleet_manager", "operator", "supervisor"].contains(&role)
        }
        "drivers" => {
            owners.contains(&role) || ["dispatcher", "fleet_manager", "supervisor"].contains(&role)
        }
        "invoices" | "ledger" => owners.contains(&role) || role == "accountant",
        "inventory" => {
            owners.contains(&role)
                || [
                    "store_manager",
                    "operator",
                    "supervisor",
                    "dispatcher",
                    "quality_engineer",
                ]
                .contains(&role)
        }
        "plants" => {
            owners.contains(&role)
                || [
                    "dispatcher",
                    "operator",
                    "supervisor",
                    "quality_engineer",
                    "fleet_manager",
                    "store_manager",
                    "accountant",
                ]
                .contains(&role)
        }
        // Restricted original features require dedicated web-only provenance and permission
        // checks; they are NOT exposed by this operational staff collection.
        "kyc" | "users" => false,
        _ => return None,
    };
    if !permits {
        return Some(("FORBIDDEN", "Not authorized to view this collection"));
    }
    Some(match kind {
        "orders" => ("Orders", "No orders yet"),
        "dispatch" => ("Dispatch Queue", "Nothing to dispatch"),
        "production" => ("Production Queue", "No orders in production"),
        "quality" => ("Quality Register", "No batches to inspect"),
        "incidents" => ("Incidents", "No incidents reported"),
        "fleet" => ("Fleet", "No vehicles"),
        "drivers" => ("Drivers", "No drivers linked"),
        "invoices" => ("Invoices", "No invoices raised"),
        "ledger" => ("Customer Ledger", "No ledger entries"),
        "inventory" => ("Stock Levels", "No materials tracked"),
        "plants" => ("Plants", "No plants registered"),
        _ => unreachable!(),
    })
}

fn collection_sql(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "orders" => {
            r#"
SELECT o.id::text id, 'cube-outline' icon,
       o.order_number || ' · ' || o.concrete_grade primary_text,
       COALESCE(u.full_name, 'Customer') || ' — ' || o.total_quantity_m3::text || ' m³' secondary_text,
       s.name meta_text, o.status badge, o.status badge_status
FROM orders o JOIN scope sc ON sc.id = o.plant_id
LEFT JOIN users u ON u.id = o.customer_id
LEFT JOIN customer_sites s ON s.id = o.site_id
ORDER BY o.created_at DESC LIMIT 500
"#
        }
        "dispatch" => {
            r#"
SELECT o.id::text id, 'cube-outline' icon,
       o.order_number || ' · ' || o.concrete_grade primary_text,
       COALESCE(u.full_name, 'Customer') || ' — ' || o.total_quantity_m3::text || ' m³' secondary_text,
       s.name meta_text, o.status badge, o.status badge_status
FROM orders o JOIN scope sc ON sc.id = o.plant_id
LEFT JOIN users u ON u.id = o.customer_id LEFT JOIN customer_sites s ON s.id = o.site_id
WHERE lower(o.status) IN ('confirmed','ready_to_dispatch','scheduled','in_production',
   'produced','production_complete','dispatched','in_transit','at_site','pouring')
ORDER BY o.updated_at DESC LIMIT 500
"#
        }
        "production" => {
            r#"
SELECT o.id::text id, 'cube-outline' icon,
       o.order_number || ' · ' || o.concrete_grade primary_text,
       COALESCE(u.full_name, 'Customer') || ' — ' || o.total_quantity_m3::text || ' m³' secondary_text,
       s.name meta_text, o.status badge, o.status badge_status
FROM orders o JOIN scope sc ON sc.id = o.plant_id
LEFT JOIN users u ON u.id = o.customer_id LEFT JOIN customer_sites s ON s.id = o.site_id
WHERE lower(o.status) IN ('confirmed','scheduled','in_production','produced','production_complete')
ORDER BY o.updated_at DESC LIMIT 500
"#
        }
        "quality" => {
            r#"
SELECT o.id::text id, 'flask-outline' icon,
       o.concrete_grade || ' · ' || o.order_number primary_text,
       o.total_quantity_m3::text || ' m³ — ' || COALESCE(s.name, '') secondary_text,
       o.status meta_text,
       CASE WHEN qc.id IS NULL THEN 'Pending QC'
            WHEN qc.record_source <> 'ENGINEER_INSPECTION' THEN 'Legacy QC (unverified)'
            ELSE 'Engineer ' || COALESCE(qc.result, 'assessment pending') END badge,
       CASE WHEN qc.record_source='ENGINEER_INSPECTION' AND qc.result='PASS' THEN 'DELIVERED'
            WHEN qc.record_source='ENGINEER_INSPECTION' AND qc.result='FAIL' THEN 'REJECTED'
            ELSE 'PENDING' END badge_status
FROM orders o JOIN scope sc ON sc.id = o.plant_id
LEFT JOIN customer_sites s ON s.id = o.site_id
LEFT JOIN LATERAL (SELECT id,result,record_source FROM cube_tests c WHERE c.order_id=o.id
    ORDER BY c.created_at DESC,c.id DESC LIMIT 1) qc ON TRUE
WHERE lower(o.status) IN ('in_production','produced','production_complete',
   'dispatched','in_transit','delivered')
ORDER BY o.updated_at DESC LIMIT 500
"#
        }
        "incidents" => {
            r#"
SELECT a.id::text id, 'warning-outline' icon,
       a.alert_type || ' · ' || COALESCE(u.full_name, 'Driver') primary_text,
       COALESCE(a.message, 'No details') secondary_text,
       o.order_number meta_text, a.status badge,
       CASE WHEN upper(a.status) = 'RESOLVED' THEN 'RESOLVED'
            WHEN upper(a.status) = 'RESPONDING' THEN 'RESPONDING'
            ELSE 'CRITICAL' END badge_status
FROM driver_sos_alerts a
JOIN users u ON u.id = a.driver_id
JOIN driver_sos_plant_scope inc ON inc.id = a.id
JOIN scope sc ON sc.id = inc.plant_id
LEFT JOIN order_loads l ON l.id = a.load_id
LEFT JOIN orders o ON o.id = l.order_id
ORDER BY a.created_at DESC LIMIT 300
"#
        }
        "fleet" => {
            r#"
SELECT m.id::text id, 'bus-outline' icon,
       m.registration_number primary_text,
       'Capacity ' || m.capacity_m3::text || ' m³' secondary_text,
       u.full_name meta_text, m.status badge,
       CASE WHEN lower(m.status) IN ('idle','available') THEN 'DELIVERED'
            ELSE 'DISPATCHED' END badge_status
FROM transit_mixers m JOIN scope sc ON sc.id = m.plant_id
LEFT JOIN users u ON u.id = m.driver_id
ORDER BY m.registration_number LIMIT 500
"#
        }
        "drivers" => {
            r#"
SELECT DISTINCT ON (u.id) u.id::text id, 'person-outline' icon,
       u.full_name primary_text, u.phone secondary_text,
       m.registration_number meta_text,
       CASE WHEN u.is_active THEN 'Active' ELSE 'Inactive' END badge,
       CASE WHEN u.is_active THEN 'DELIVERED' ELSE 'REJECTED' END badge_status
FROM users u
JOIN (
    SELECT plant_id, user_id driver_id FROM plant_staff
    WHERE is_active AND removed_at IS NULL AND role='driver'
    UNION
    SELECT plant_id, driver_id FROM driver_employment_profiles WHERE is_active
    UNION
    SELECT plant_id, driver_id FROM transit_mixers WHERE driver_id IS NOT NULL
) assignment ON assignment.driver_id = u.id
JOIN scope sc ON sc.id = assignment.plant_id
LEFT JOIN transit_mixers m ON m.driver_id = u.id AND m.plant_id = assignment.plant_id
WHERE u.role = 'driver'
ORDER BY u.id, m.registration_number LIMIT 500
"#
        }
        "invoices" => {
            r#"
SELECT i.id::text id, 'receipt-outline' icon,
       i.invoice_number || ' · ' || COALESCE(u.full_name, 'Customer') primary_text,
       'Total ₹' || i.total_amount::text secondary_text,
       'Paid ₹' || COALESCE(p.paid, 0)::text || ' · Balance ₹' ||
         (i.total_amount - COALESCE(p.paid, 0))::text meta_text,
       i.status badge, i.status badge_status
FROM plant_invoices i JOIN scope sc ON sc.id = i.plant_id
LEFT JOIN users u ON u.id = i.customer_id
LEFT JOIN LATERAL (
    SELECT SUM(amount) paid FROM plant_payments WHERE invoice_id = i.id
) p ON TRUE
ORDER BY i.created_at DESC LIMIT 500
"#
        }
        "ledger" => {
            r#"
SELECT MIN(i.id::text) id, 'person-circle-outline' icon,
       COALESCE(u.full_name, 'Customer') primary_text,
       'Billed ₹' || SUM(i.total_amount)::text || ' · Paid ₹' ||
         SUM(COALESCE(p.paid, 0))::text secondary_text,
       'Balance ₹' || (SUM(i.total_amount) - SUM(COALESCE(p.paid, 0)))::text meta_text,
       CASE WHEN SUM(i.total_amount) - SUM(COALESCE(p.paid, 0)) <= 0
            THEN 'Cleared' ELSE 'Due' END badge,
       CASE WHEN SUM(i.total_amount) - SUM(COALESCE(p.paid, 0)) <= 0
            THEN 'DELIVERED' ELSE 'REJECTED' END badge_status
FROM plant_invoices i JOIN scope sc ON sc.id = i.plant_id
LEFT JOIN users u ON u.id = i.customer_id
LEFT JOIN LATERAL (
    SELECT SUM(amount) paid FROM plant_payments WHERE invoice_id = i.id
) p ON TRUE
GROUP BY i.customer_id, u.full_name ORDER BY primary_text LIMIT 500
"#
        }
        "inventory" => {
            r#"
SELECT m.id::text id, 'cube-outline' icon, m.name primary_text,
       m.current_stock::text || ' ' || m.unit || ' in stock' secondary_text,
       'Reorder ≤ ' || m.minimum_stock::text || ' ' || m.unit meta_text,
       CASE WHEN m.current_stock <= m.minimum_stock THEN 'LOW' ELSE 'OK' END badge,
       CASE WHEN m.current_stock <= m.minimum_stock THEN 'REJECTED' ELSE 'DELIVERED' END badge_status
FROM plant_materials m JOIN scope sc ON sc.id = m.plant_id
ORDER BY m.name LIMIT 500
"#
        }
        "plants" => {
            r#"
SELECT p.id::text id, 'business-outline' icon, p.name primary_text,
       p.city || ' · ' || p.state secondary_text, p.contact_phone meta_text,
       CASE WHEN p.is_active THEN 'Active' ELSE 'Inactive' END badge,
       CASE WHEN p.is_active THEN 'DELIVERED' ELSE 'PENDING' END badge_status
FROM rmc_plants p JOIN scope sc ON sc.id = p.id
ORDER BY p.name LIMIT 500
"#
        }
        _ => return None,
    })
}

pub async fn get_staff_collection(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path(kind): Path<String>,
) -> Result<Json<Value>, AppError> {
    let (title, empty) = collection_policy(&kind, &auth_user.role)
        .ok_or_else(|| AppError::NotFound("Unknown staff collection".to_owned()))?;
    if title == "FORBIDDEN" {
        return Err(AppError::Forbidden(empty.to_owned()));
    }

    let scoped: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM rmc_plants p WHERE p.is_active = TRUE AND (p.owner_id = $1 OR EXISTS (SELECT 1 FROM plant_staff ps WHERE ps.plant_id = p.id AND ps.user_id = $1 AND ps.is_active = TRUE)))",
    )
    .bind(auth_user.user_id)
    .fetch_one(&state.db).await?;
    if !scoped {
        return Err(AppError::Forbidden("No assigned active plant".to_owned()));
    }

    // Grant enforcement is a separate server-side boundary from the module cards.
    // Resolve the exact staff plant (never a client-supplied ID), then validate
    // the effective Owner-configured grant on every collection request.
    if super::staff_module_permissions::STAFF_ROLES.contains(&auth_user.role.as_str()) {
        let module = match kind.as_str() {
            "orders" | "dispatch" => Some("dispatch_queue"),
            "production" => Some("production_queue"),
            "quality" => Some("quality_register"),
            "incidents" => Some("incidents"),
            "fleet" => Some("fleet_availability"),
            "drivers" if auth_user.role == "fleet_manager" || auth_user.role == "admin" => {
                Some("driver_roster")
            }
            "drivers" => Some("fleet_availability"),
            "invoices" | "ledger" => Some("billing_ledger"),
            "inventory" => Some("material_inventory"),
            // The plant directory is identity-scoped by its existing SQL query.
            "plants" => None,
            _ => None,
        };
        if let Some(module) = module {
            let plants: Vec<uuid::Uuid> = sqlx::query_scalar(
                "SELECT ps.plant_id FROM plant_staff ps JOIN rmc_plants p ON p.id=ps.plant_id
                 JOIN users u ON u.id=ps.user_id
                 WHERE ps.user_id=$1 AND ps.is_active=TRUE AND ps.role=$2
                 AND ps.removed_at IS NULL AND ps.employment_status='ACTIVE'
                 AND u.role=ps.role AND u.is_active=TRUE AND p.is_active=TRUE
                 ORDER BY ps.plant_id LIMIT 2",
            )
            .bind(auth_user.user_id)
            .bind(&auth_user.role)
            .fetch_all(&state.db)
            .await?;
            if plants.len() != 1 {
                return Err(AppError::Forbidden(
                    "A single active plant staff assignment is required".into(),
                ));
            }
            super::staff_module_permissions::require(
                &state,
                &auth_user,
                plants[0],
                module,
                super::staff_module_permissions::Action::View,
            )
            .await?;
        }
    }

    let sql = format!(
        "{} {}",
        SCOPE,
        collection_sql(&kind).expect("allowed collection has SQL")
    );
    let rows = sqlx::query(&sql)
        .bind(auth_user.user_id)
        .bind(&auth_user.role)
        .fetch_all(&state.db)
        .await?;
    let can_nav_dispatch =
        ["dispatcher", "supervisor", "owner", "plant_owner"].contains(&auth_user.role.as_str());
    let can_ack_incidents = if kind == "incidents" && auth_user.role == "supervisor" {
        let plant: Option<uuid::Uuid> = sqlx::query_scalar(
            "SELECT ps.plant_id FROM plant_staff ps JOIN users u ON u.id=ps.user_id
             WHERE ps.user_id=$1 AND ps.role='supervisor' AND ps.is_active=TRUE
               AND u.is_active=TRUE AND u.role='supervisor' LIMIT 1",
        )
        .bind(auth_user.user_id)
        .fetch_optional(&state.db)
        .await?;
        if let Some(plant) = plant {
            super::staff_module_permissions::require(
                &state,
                &auth_user,
                plant,
                "incidents",
                super::staff_module_permissions::Action::Edit,
            )
            .await
            .is_ok()
        } else {
            false
        }
    } else {
        false
    };
    let items: Vec<Value> = rows
        .iter()
        .map(|row| {
            let id: String = row.get("id");
            let status: String = row.get("badge_status");
            let badge: String = row.get("badge");
            let actions: Vec<Value> =
                if kind == "incidents" && can_ack_incidents && badge.eq_ignore_ascii_case("OPEN") {
                    vec![json!({
                        "key": "acknowledge-incident",
                        "label": "Acknowledge / Respond",
                        "style": "outline",
                        "path": format!("/staff/incidents/{id}/acknowledge"),
                        "input": "reason"
                    })]
                } else {
                    Vec::new()
                };
            let nav = if kind == "dispatch"
                && can_nav_dispatch
                && !status.eq_ignore_ascii_case("delivered")
            {
                Some(format!("/dispatch-order/{}", id))
            } else if kind == "quality" {
                Some(format!("/quality-test/{}", id))
            } else {
                None
            };
            json!({
                "id": id,
                "icon": row.get::<String, _>("icon"),
                "primary": row.get::<String, _>("primary_text"),
                "secondary": row.get::<Option<String>, _>("secondary_text"),
                "meta": row.get::<Option<String>, _>("meta_text"),
                "badge": badge,
                "badge_status": status,
                "nav": nav,
                "actions": actions
            })
        })
        .collect();

    Ok(Json(
        json!({ "title": title, "empty": empty, "items": items, "success": true }),
    ))
}

// Explicitly allowlisted, minimal projections for additional adaptive modules.
fn adaptive_collection_contract(kind: &str) -> Option<(&'static str, &'static str, &'static str)> {
    Some(match kind {
        "challans" => (
            "Challan & Gate Pass",
            "No issued challans",
            r#"SELECT c.id::text id,'document-outline' icon,c.challan_number primary_text,o.order_number secondary_text,concat('Gate pass: ',coalesce(g.pass_number,'Not issued')) meta_text,c.status badge,c.status badge_status FROM challans c JOIN order_loads l ON l.id=c.load_id JOIN orders o ON o.id=l.order_id JOIN scope sc ON sc.id=o.plant_id LEFT JOIN gate_passes g ON g.load_id=c.load_id ORDER BY c.created_at DESC LIMIT 500"#,
        ),
        "payroll" => (
            "Payroll",
            "No payroll periods",
            r#"SELECT p.id::text id,'receipt-outline' icon,concat(p.year,'-',lpad(p.month::text,2,'0')) primary_text,concat(p.employee_count,' employees') secondary_text,concat('Net ₹',p.total_net) meta_text,CASE WHEN p.is_closed THEN 'Closed' ELSE 'Open' END badge,CASE WHEN p.is_closed THEN 'DELIVERED' ELSE 'PENDING' END badge_status FROM payroll_closures p JOIN scope sc ON sc.id=p.plant_id ORDER BY p.year DESC,p.month DESC LIMIT 120"#,
        ),
        "mix-designs" => (
            "Mix Designs",
            "No mix designs",
            r#"SELECT m.id::text id,'flask-outline' icon,m.grade primary_text,concat('Version ',m.version,' · Cement ',m.cement_kg,' kg') secondary_text,concat('Water ',m.water_litre,' L · Slump ',m.target_slump_mm,' mm') meta_text,CASE WHEN m.active THEN 'Active' ELSE 'Inactive' END badge,CASE WHEN m.active THEN 'DELIVERED' ELSE 'PENDING' END badge_status FROM plant_mix_designs m JOIN scope sc ON sc.id=m.plant_id ORDER BY m.grade,m.version DESC LIMIT 500"#,
        ),
        "diesel" => (
            "Diesel Ledger",
            "No diesel transactions",
            r#"SELECT d.id::text id,'speedometer-outline' icon,d.transaction_type primary_text,concat(d.litres,' L · ₹',coalesce(d.rate_per_litre,0),'/L') secondary_text,d.transaction_date::text meta_text,'Recorded' badge,'DELIVERED' badge_status FROM diesel_transactions d JOIN scope sc ON sc.id=d.plant_id ORDER BY d.transaction_date DESC,d.created_at DESC LIMIT 500"#,
        ),
        "suppliers" => (
            "Suppliers",
            "No suppliers",
            r#"SELECT s.id::text id,'business-outline' icon,s.name primary_text,NULL::text secondary_text,NULL::text meta_text,CASE WHEN s.active THEN 'Active' ELSE 'Inactive' END badge,CASE WHEN s.active THEN 'DELIVERED' ELSE 'PENDING' END badge_status FROM plant_suppliers s JOIN scope sc ON sc.id=s.plant_id ORDER BY s.name LIMIT 500"#,
        ),
        "purchases" => (
            "Purchase Receipts",
            "No purchase receipts",
            r#"SELECT r.id::text id,'cart-outline' icon,r.receipt_number primary_text,concat('₹',r.total_amount) secondary_text,r.receipt_date::text meta_text,'Recorded' badge,'DELIVERED' badge_status FROM purchase_receipts r JOIN scope sc ON sc.id=r.plant_id ORDER BY r.receipt_date DESC,r.created_at DESC LIMIT 500"#,
        ),
        "quotations" => (
            "Quotations",
            "No quotations",
            r#"SELECT q.id::text id,'document-text-outline' icon,q.quotation_number primary_text,concat(q.grade,' · ',q.quantity_m3,' m³ · ₹',q.total_amount) secondary_text,q.valid_until::text meta_text,q.status badge,q.status badge_status FROM plant_quotations q JOIN scope sc ON sc.id=q.plant_id ORDER BY q.created_at DESC LIMIT 500"#,
        ),
        "expenses" => (
            "Expenses",
            "No expenses",
            r#"SELECT e.id::text id,'wallet-outline' icon,e.category primary_text,concat('₹',e.amount) secondary_text,e.expense_date::text meta_text,'Recorded' badge,'DELIVERED' badge_status FROM plant_expenses e JOIN scope sc ON sc.id=e.plant_id ORDER BY e.expense_date DESC,e.created_at DESC LIMIT 500"#,
        ),
        "rate-cards" => (
            "Rate Cards",
            "No rate cards",
            r#"SELECT r.id::text id,'pricetag-outline' icon,r.grade primary_text,concat('₹',r.rate_per_m3,' / m³') secondary_text,r.effective_from::text meta_text,CASE WHEN r.active THEN 'Active' ELSE 'Inactive' END badge,CASE WHEN r.active THEN 'DELIVERED' ELSE 'PENDING' END badge_status FROM plant_rate_cards r JOIN scope sc ON sc.id=r.plant_id ORDER BY r.grade,r.effective_from DESC LIMIT 500"#,
        ),
        "workforce" => (
            "Workforce & Attendance",
            "No attendance records",
            r#"SELECT a.id::text id,'calendar-outline' icon,u.full_name primary_text,a.attendance_date::text secondary_text,concat('Check in: ',coalesce(to_char(a.check_in_time AT TIME ZONE 'Asia/Kolkata','HH24:MI'),'—'),' · Out: ',coalesce(to_char(a.check_out_time AT TIME ZONE 'Asia/Kolkata','HH24:MI'),'—')) meta_text,a.status badge,a.status badge_status FROM workforce_attendance a JOIN scope sc ON sc.id=a.plant_id JOIN users u ON u.id=a.user_id ORDER BY a.attendance_date DESC,a.id LIMIT 500"#,
        ),
        "incidents" => (
            "Incidents",
            "No incidents reported",
            r#"SELECT a.id::text id,'warning-outline' icon,a.alert_type primary_text,NULL::text secondary_text,o.order_number meta_text,a.status badge,CASE WHEN upper(a.status)='RESOLVED' THEN 'RESOLVED' WHEN upper(a.status)='RESPONDING' THEN 'RESPONDING' ELSE 'CRITICAL' END badge_status FROM driver_sos_alerts a JOIN driver_sos_plant_scope inc ON inc.id=a.id JOIN scope sc ON sc.id=inc.plant_id LEFT JOIN order_loads l ON l.id=a.load_id LEFT JOIN orders o ON o.id=l.order_id AND o.plant_id=sc.id ORDER BY a.created_at DESC LIMIT 300"#,
        ),
        "reports" => (
            "Plant Reports",
            "No order records",
            r#"SELECT o.status::text id,'bar-chart-outline' icon,o.status primary_text,concat(count(*),' orders') secondary_text,concat(sum(o.total_quantity_m3),' m³ ordered') meta_text,'Summary' badge,'DELIVERED' badge_status FROM orders o JOIN scope sc ON sc.id=o.plant_id GROUP BY o.status ORDER BY o.status"#,
        ),
        "driver-roster" => (
            "Driver Roster",
            "No linked drivers",
            r#"SELECT DISTINCT ON(u.id) u.id::text id,'person-outline' icon,u.full_name primary_text,m.registration_number secondary_text,NULL::text meta_text,CASE WHEN u.is_active THEN 'Active' ELSE 'Inactive' END badge,CASE WHEN u.is_active THEN 'DELIVERED' ELSE 'PENDING' END badge_status FROM driver_employment_profiles d JOIN scope sc ON sc.id=d.plant_id JOIN users u ON u.id=d.driver_id LEFT JOIN transit_mixers m ON m.driver_id=u.id AND m.plant_id=d.plant_id WHERE d.is_active AND d.released_at IS NULL AND u.role='driver' ORDER BY u.id,m.registration_number LIMIT 500"#,
        ),
        "employees" => (
            "Employee Master",
            "No linked employees",
            r#"SELECT ps.id::text id,'people-outline' icon,u.full_name primary_text,ps.role secondary_text,h.employee_code meta_text,ps.employment_status badge,ps.employment_status badge_status FROM plant_staff ps JOIN scope sc ON sc.id=ps.plant_id JOIN users u ON u.id=ps.user_id LEFT JOIN employee_hr_profiles h ON h.user_id=u.id AND h.plant_id=ps.plant_id WHERE ps.removed_at IS NULL ORDER BY u.full_name LIMIT 500"#,
        ),
        _ => {
            let (title, empty) = collection_policy(kind, "plant_owner")?;
            (title, empty, collection_sql(kind)?)
        }
    })
}

/// Cross-role read-only workspace. Reuse the fixed collection SQL but never expose
/// the ordinary role-dependent mutation links. The scope CTE rechecks the
/// active assignment, owner, MFA and exact module in the same data query.
pub async fn get_adaptive_collection(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path(kind): Path<String>,
) -> Result<Json<Value>, AppError> {
    use super::staff_adaptive_workspace as adaptive;
    let module = adaptive::collection_module(&kind)
        .ok_or_else(|| AppError::Forbidden("Unsupported adaptive workspace collection".into()))?;
    let workspace = adaptive::effective(&state.db, &auth_user).await?;
    if workspace.is_none() {
        return Err(AppError::Forbidden(
            "Active adaptive workspace required".into(),
        ));
    }
    let (title, empty, source) = adaptive_collection_contract(&kind)
        .ok_or_else(|| AppError::NotFound("Unknown collection".into()))?;
    let query = format!(
        "WITH scope AS (SELECT w.plant_id AS id {} AND $3=ANY(w.modules)) {}",
        adaptive::ACTIVE_SCOPE,
        source
    );
    // A stale or forged route cannot recover unallocated records: the CTE
    // selects no plant unless the exact server-side grant is still effective.
    let permitted: bool = sqlx::query_scalar(&format!(
        "SELECT EXISTS(SELECT 1 {} AND $3=ANY(w.modules))",
        adaptive::ACTIVE_SCOPE
    ))
    .bind(auth_user.user_id)
    .bind(&auth_user.role)
    .bind(module)
    .fetch_one(&state.db)
    .await?;
    if !permitted {
        return Err(AppError::Forbidden(
            "Module not allocated to this workspace".into(),
        ));
    }
    let rows = sqlx::query(&query)
        .bind(auth_user.user_id)
        .bind(&auth_user.role)
        .bind(module)
        .fetch_all(&state.db)
        .await?;
    let mut permitted_actions = Vec::new();
    for action in adaptive::AdaptiveAction::ALL
        .into_iter()
        .filter(|action| action.module() == module)
    {
        let allowed = sqlx::query_scalar::<_, bool>(&format!(
            "SELECT EXISTS(SELECT 1 {} AND $3=ANY(w.actions)
            AND ({}=$5 OR ($6 AND cardinality(w.operational_roles)=0))
            AND NOT EXISTS(SELECT 1 FROM plant_staff_module_permissions g
                WHERE g.plant_id=w.plant_id AND g.user_id=w.user_id
                AND g.module_key=$4 AND NOT g.can_edit))",
            adaptive::ACTIVE_SCOPE,
            adaptive::ACTIVE_OPERATIONAL_ROLE
        ))
        .bind(auth_user.user_id)
        .bind(&auth_user.role)
        .bind(action.id())
        .bind(action.module())
        .bind(action.operational_role())
        .bind(action.accepts_legacy_allocation())
        .fetch_one(&state.db)
        .await?;
        if allowed {
            permitted_actions.push(action);
        }
    }
    let items: Vec<Value> = rows
        .iter()
        .map(|row| {
            let id: String = row.get("id");
            let badge: String = row.get("badge");
            let mut actions = Vec::new();
            for action in &permitted_actions {
                let (key, label, suffix, input, sign, body) = match action {
                    adaptive::AdaptiveAction::AcknowledgeIncident
                        if badge.eq_ignore_ascii_case("OPEN") =>
                    {
                        (
                            "acknowledge-incident",
                            "Acknowledge / Respond",
                            "acknowledge",
                            Some("reason"),
                            None,
                            None,
                        )
                    }
                    adaptive::AdaptiveAction::StartProduction
                        if matches!(badge.as_str(), "confirmed" | "scheduled") =>
                    {
                        (
                            "start-production",
                            "Start Production",
                            "start",
                            None,
                            None,
                            None,
                        )
                    }
                    adaptive::AdaptiveAction::CompleteProduction if badge == "in_production" => (
                        "complete-production",
                        "Complete Production",
                        "complete",
                        None,
                        None,
                        None,
                    ),
                    adaptive::AdaptiveAction::RecordProductionBatch if badge == "in_production" => {
                        (
                            "record-batch",
                            "Record batch",
                            "batch",
                            Some("batch"),
                            None,
                            None,
                        )
                    }
                    adaptive::AdaptiveAction::InventoryAdjust => (
                        "restock-material",
                        "Restock Material",
                        "adjust",
                        Some("amount"),
                        Some(1),
                        None,
                    ),
                    adaptive::AdaptiveAction::FleetStatus
                        if matches!(badge.to_ascii_lowercase().as_str(), "idle" | "available") =>
                    {
                        (
                            "mark-maintenance",
                            "Set Maintenance",
                            "status",
                            None,
                            None,
                            Some(json!({"status": "maintenance"})),
                        )
                    }
                    adaptive::AdaptiveAction::FleetStatus
                        if matches!(
                            badge.to_ascii_lowercase().as_str(),
                            "maintenance" | "inactive"
                        ) =>
                    {
                        (
                            "mark-available",
                            "Set Available",
                            "status",
                            None,
                            None,
                            Some(json!({"status": "idle"})),
                        )
                    }
                    adaptive::AdaptiveAction::DispatchAdvance
                        if matches!(
                            badge.to_ascii_lowercase().as_str(),
                            "produced" | "production_complete" | "ready_to_dispatch"
                        ) =>
                    {
                        (
                            "dispatch-load",
                            "Dispatch Load",
                            "dispatch",
                            None,
                            None,
                            None,
                        )
                    }
                    _ => continue,
                };
                let mut action_json = json!({
                    "key": key,
                    "label": label,
                    "style": "outline",
                    "input": input,
                    "path": format!("/staff/adaptive-workspace/{kind}/{id}/{suffix}")
                });
                if let Some(sign_val) = sign {
                    action_json["sign"] = json!(sign_val);
                }
                if let Some(body_val) = body {
                    action_json["body"] = body_val;
                }
                actions.push(action_json);
            }
            json!({
                "id":id,
                "icon":row.get::<String,_>("icon"),
                "primary":row.get::<String,_>("primary_text"),
                "secondary":row.get::<Option<String>,_>("secondary_text"),
                "meta":row.get::<Option<String>,_>("meta_text"),
                "badge":badge,
                "badge_status":row.get::<String,_>("badge_status"),
                "nav":null,
                "actions":actions
            })
        })
        .collect();
    Ok(Json(
        json!({"title":title,"empty":empty,"items":items,"success":true}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operational_collection_policy_is_role_scoped() {
        for kind in [
            "orders",
            "dispatch",
            "production",
            "quality",
            "incidents",
            "fleet",
            "drivers",
            "invoices",
            "ledger",
            "inventory",
            "plants",
        ] {
            assert!(collection_policy(kind, "plant_owner").is_some());
            assert!(collection_sql(kind).is_some());
            assert_eq!(collection_policy(kind, "driver").unwrap().0, "FORBIDDEN");
            assert_eq!(collection_policy(kind, "customer").unwrap().0, "FORBIDDEN");
            assert_eq!(
                collection_policy(kind, "central_admin").unwrap().0,
                "FORBIDDEN"
            );
        }
        assert_eq!(
            collection_policy("invoices", "operator").unwrap().0,
            "FORBIDDEN"
        );
        assert_eq!(
            collection_policy("inventory", "accountant").unwrap().0,
            "FORBIDDEN"
        );
        assert_eq!(collection_policy("users", "admin").unwrap().0, "FORBIDDEN");
        assert_eq!(collection_policy("kyc", "admin").unwrap().0, "FORBIDDEN");
        assert!(collection_policy("does_not_exist", "owner").is_none());
    }

    #[test]
    fn all_live_queries_filter_through_plant_scope() {
        for kind in [
            "orders",
            "dispatch",
            "production",
            "quality",
            "incidents",
            "fleet",
            "drivers",
            "invoices",
            "ledger",
            "inventory",
            "plants",
        ] {
            assert!(collection_sql(kind).unwrap().contains("scope"));
        }
        assert!(SCOPE.contains("p.owner_id = $1"));
        assert!(SCOPE.contains("ps.user_id = $1"));
        assert!(SCOPE.contains("ps.is_active = TRUE"));
    }
}
