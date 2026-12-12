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

#[sqlx::test]
async fn variance_review_queue_drains_beyond_thirty_observations(db: PgPool) {
    let owner = seed_user(&db, "plant_owner", "Queue owner").await;
    let customer = seed_user(&db, "customer", "Queue buyer").await;
    let plant = seed_plant(&db, owner, "QUEUE").await;
    let site: Uuid = sqlx::query_scalar(
        "INSERT INTO customer_sites(customer_id,name,address_line,city,state,pincode,latitude,longitude,contact_person,contact_phone)
         VALUES($1,'Queue Site','Plot A','Mumbai','MH','400001',19.076,72.877,'Buyer','9999999999') RETURNING id",
    )
    .bind(customer)
    .fetch_one(&db)
    .await
    .unwrap();
    let order: Uuid = sqlx::query_scalar(
        "INSERT INTO orders(order_number,customer_id,plant_id,site_id,concrete_grade,total_quantity_m3,delivery_date,delivery_time_slot,total_amount,status)
         VALUES('ORD-QUEUE',$1,$2,$3,'M25',40,CURRENT_DATE,'10:00',200000,'accepted') RETURNING id",
    )
    .bind(customer)
    .bind(plant)
    .bind(site)
    .fetch_one(&db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO plant_integration_requests(plant_id,category,owner_id,status)
         VALUES($1,'batch',$2,'APPROVED')",
    )
    .bind(plant)
    .bind(owner)
    .execute(&db)
    .await
    .unwrap();
    let device = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO industrial_devices(id,plant_id,category,commissioning_revision,model,firmware,
         interface_name,source_mode,credential_digest,created_by,expires_at)
         VALUES($1,$2,'batch',1,'synthetic','1','fixture','PILOT',$3,$4,now()+interval '1 day')",
    )
    .bind(device)
    .bind(plant)
    .bind(vec![0_u8; 32])
    .bind(owner)
    .execute(&db)
    .await
    .unwrap();
    let mut events = Vec::new();
    for i in 0..32_i32 {
        let batch: Uuid = sqlx::query_scalar(
            "INSERT INTO production_batches(order_id,plant_id,batcher_id,quantity,request_payload)
             VALUES($1,$2,$3,1,'{}'::jsonb) RETURNING id",
        )
        .bind(order)
        .bind(plant)
        .bind(owner)
        .fetch_one(&db)
        .await
        .unwrap();
        let event = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO industrial_observations(device_id,event_id,plant_id,kind,source_mode,
             batch_id,observed_at,received_at,envelope)
             VALUES($1,$2,$3,'batch','PILOT',$4,now(),now()+$5*interval '1 second',
             '{\"payload\":{\"materials\":[]}}'::jsonb)",
        )
        .bind(device)
        .bind(event)
        .bind(plant)
        .bind(batch)
        .bind(i)
        .execute(&db)
        .await
        .unwrap();
        events.push(event);
    }
    let sql = include_str!("../src/routes/industrial_variance/report.sql");
    let before: Value = sqlx::query_scalar(sql)
        .bind(plant)
        .bind(owner)
        .fetch_one(&db)
        .await
        .unwrap();
    let rows = before["recent"].as_array().unwrap();
    assert_eq!(rows.len(), 30);
    assert_eq!(rows[0]["event_id"], json!(events[0]));
    assert_eq!(rows[29]["event_id"], json!(events[29]));
    sqlx::query(
        "INSERT INTO industrial_observation_reviews(device_id,event_id,reviewer_id,outcome,evidence_reference,reason)
         VALUES($1,$2,$3,'ACCEPTED_FOR_ANALYSIS','fixture report','synthetic test review')",
    )
    .bind(device)
    .bind(events[0])
    .bind(owner)
    .execute(&db)
    .await
    .unwrap();
    let after: Value = sqlx::query_scalar(sql)
        .bind(plant)
        .bind(owner)
        .fetch_one(&db)
        .await
        .unwrap();
    let rows = after["recent"].as_array().unwrap();
    assert_eq!(rows.len(), 30);
    assert_eq!(rows[0]["event_id"], json!(events[1]));
    assert_eq!(rows[29]["event_id"], json!(events[30]));
    assert!(rows.iter().all(|row| row["outcome"].is_null()));
}
