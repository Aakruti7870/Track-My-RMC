//! Exercise the real database transition contract without a provider or live money.
use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use sqlx::PgPool;
use uuid::Uuid;

async fn plant(db: &PgPool, owner: Uuid, code: &str) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO rmc_plants(owner_id,name,code,latitude,longitude,address_line,city,state,pincode,contact_phone,is_active)
         VALUES($1,$2,$2,19,73,'Fixture','Panvel','MH','410206','9000000000',TRUE) RETURNING id",
    )
    .bind(owner)
    .bind(code)
    .fetch_one(db)
    .await
    .unwrap()
}

async fn reserve(
    db: &PgPool,
    plant_id: Uuid,
    payer: Uuid,
    sku: &str,
    key: &str,
) -> Result<Uuid, sqlx::Error> {
    let id = Uuid::new_v4();
    let amount = match sku {
        "ESSENTIAL_1M" => 999900_i64,
        "ENTERPRISE_12M" => 7999900,
        "PROMOTION_7D" => 49900,
        "PROMOTION_15D" => 89900,
        "PROMOTION_30D" => 149900,
        _ => unreachable!("Unsupported test fixture SKU"),
    };
    sqlx::query_scalar(
        "INSERT INTO commercial_cashfree_sandbox_orders
         (id,plant_id,payer_id,request_key,gateway_order_id,sku,amount_minor,terms_version,business_name,billing_email)
         VALUES($1,$2,$3,$4,$5,$6,$7,'test','Fixture','test@example.invalid') RETURNING id",
    )
    .bind(id)
    .bind(plant_id)
    .bind(payer)
    .bind(key)
    .bind(format!("test-{id}"))
    .bind(sku)
    .bind(amount)
    .fetch_one(db)
    .await
}

async fn verify(db: &PgPool, order: Uuid, paid_at: &str) {
    let mut tx = db.begin().await.unwrap();
    sqlx::query(
        "SELECT p.id FROM rmc_plants p JOIN commercial_cashfree_sandbox_orders o ON o.plant_id=p.id
         WHERE o.id=$1 FOR UPDATE OF p",
    )
    .bind(order)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query(
        "UPDATE commercial_cashfree_sandbox_orders SET status='VERIFIED',
         provider_payment_id=$2,verified_at=$3::timestamptz WHERE id=$1",
    )
    .bind(order)
    .bind(order.to_string())
    .bind(paid_at)
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
}

async fn cycle(db: &PgPool, plant: Uuid) -> Value {
    sqlx::query_scalar("SELECT commercial_sandbox_cycle($1)")
        .bind(plant)
        .fetch_one(db)
        .await
        .unwrap()
}

async fn period(db: &PgPool, order: Uuid) -> (DateTime<Utc>, DateTime<Utc>, i32) {
    sqlx::query_as(
        "SELECT starts_at,ends_at,multi_role_accounts FROM commercial_sandbox_entitlements WHERE order_id=$1",
    )
    .bind(order)
    .fetch_one(db)
    .await
    .unwrap()
}

#[sqlx::test]
async fn sandbox_payment_fulfillment_is_isolated_and_atomic(db: PgPool) {
    let owner: Uuid = sqlx::query_scalar(
        "INSERT INTO users(phone,full_name,role,hashed_password,is_active)
         VALUES('919000000011','Billing Fixture','owner','test-only',TRUE) RETURNING id",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    let a = plant(&db, owner, "TEST-CYCLE-A").await;
    let b = plant(&db, owner, "TEST-CYCLE-B").await;
    let paid_at = "2026-01-31T12:00:00+05:30";
    let first = reserve(&db, a, owner, "PROMOTION_15D", "first")
        .await
        .unwrap();
    assert_eq!(cycle(&db, a).await["used_days"], json!([]));
    assert!(reserve(&db, a, owner, "PROMOTION_7D", "busy")
        .await
        .is_err());
    verify(&db, first, paid_at).await;
    verify(&db, first, paid_at).await;
    assert_eq!(cycle(&db, a).await["available_days"], json!([7, 30]));
    assert!(reserve(&db, a, owner, "PROMOTION_15D", "repeat")
        .await
        .is_err());
    assert_eq!(cycle(&db, b).await["available_days"], json!([7, 15, 30]));

    let second = reserve(&db, a, owner, "PROMOTION_30D", "second")
        .await
        .unwrap();
    verify(&db, second, paid_at).await;
    let third = reserve(&db, a, owner, "PROMOTION_7D", "third")
        .await
        .unwrap();
    verify(&db, third, paid_at).await;
    assert_eq!(cycle(&db, a).await["cycle_number"], 2);
    assert_eq!(cycle(&db, a).await["available_days"], json!([7, 15, 30]));
    assert_eq!(period(&db, first).await.1, period(&db, second).await.0);
    assert_eq!(period(&db, second).await.1, period(&db, third).await.0);
    assert_eq!(
        (period(&db, third).await.1 - period(&db, first).await.0).num_days(),
        52
    );
    let monthly = reserve(&db, a, owner, "ESSENTIAL_1M", "monthly")
        .await
        .unwrap();
    verify(&db, monthly, paid_at).await;
    let annual = reserve(&db, a, owner, "ENTERPRISE_12M", "annual")
        .await
        .unwrap();
    verify(&db, annual, paid_at).await;
    let (start, end, slots) = period(&db, monthly).await;
    assert_eq!((end - start).num_days(), 28);
    assert_eq!(slots, 0);
    assert_eq!(period(&db, annual).await.0, end);
    assert_eq!(period(&db, annual).await.2, 3);
    assert_eq!(cycle(&db, a).await["used_days"], json!([]));

    assert!(sqlx::query(
        "UPDATE commercial_cashfree_sandbox_orders SET sku='PROMOTION_7D' WHERE id=$1"
    )
    .bind(annual)
    .execute(&db)
    .await
    .is_err());
    let live: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM plant_plan_payments WHERE plant_id=$1),
                (SELECT COUNT(*) FROM plant_plan_subscriptions WHERE plant_id=$1),
                (SELECT COUNT(*) FROM plant_promotions WHERE plant_id=$1)",
    )
    .bind(a)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(live, (0, 0, 0));
    assert!(sqlx::query("UPDATE commercial_catalog_versions SET prices=ARRAY[1]::bigint[] WHERE version=1")
        .execute(&db)
        .await
        .is_err());
    assert!(sqlx::query("UPDATE commercial_cashfree_sandbox_orders SET catalog_version=2 WHERE id=$1")
        .bind(annual)
        .execute(&db)
        .await
        .is_err());
}
