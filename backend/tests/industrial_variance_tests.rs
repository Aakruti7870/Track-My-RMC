use serde_json::{json, Value};
use sqlx::PgPool;
use uuid::Uuid;

async fn seed_user(db: &PgPool, role: &str, name: &str) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO users(phone,hashed_password,full_name,role) VALUES($1,'unused',$2,$3) RETURNING id",
    )
    .bind(format!("91{}", &Uuid::new_v4().simple().to_string()[..10]))
    .bind(name)
    .bind(role)
    .fetch_one(db)
    .await
    .unwrap()
}

async fn seed_plant(db: &PgPool, owner_id: Uuid, code_prefix: &str) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO rmc_plants(owner_id,name,code,latitude,longitude,address_line,city,state,pincode,contact_phone) \
         VALUES($1,$2,$3,19.076,72.877,'MIDC Plot 1','Mumbai','MH','400001','9999999999') RETURNING id",
    )
    .bind(owner_id)
    .bind(format!("{code_prefix} Plant"))
    .bind(format!("{code_prefix}-{}", &Uuid::new_v4().simple().to_string()[..6]))
    .fetch_one(db)
    .await
    .unwrap()
}

#[sqlx::test]
async fn variance_query_empty_scope_and_foreign_plant(db: PgPool) {
    let owner = seed_user(&db, "plant_owner", "Variance owner").await;
    let other = seed_user(&db, "plant_owner", "Other owner").await;
    let plant = seed_plant(&db, owner, "VARIANCE").await;
    let sql = include_str!("../src/routes/industrial_variance/report.sql");
    let result: Value = sqlx::query_scalar(sql)
        .bind(plant)
        .bind(owner)
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(result["eligible_batch_count"], 0);
    assert_eq!(result["recent"], json!([]));
    assert_eq!(result["comparisons"], json!([]));
    let denied: Option<Value> = sqlx::query_scalar(sql)
        .bind(plant)
        .bind(other)
        .fetch_optional(&db)
        .await
        .unwrap();
    assert!(denied.is_none());
}
