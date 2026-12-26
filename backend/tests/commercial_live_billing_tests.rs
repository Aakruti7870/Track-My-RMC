//! Live ledger transaction tests use synthetic database evidence only. No
//! credentials, network payment, real customer or provider email is used.
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

async fn fixture(db: &PgPool, name: &str) -> (Uuid, Uuid) {
    let owner: Uuid = sqlx::query_scalar(
        "INSERT INTO users(phone,email,full_name,role,hashed_password,is_active,work_email_verified_at)
         VALUES($1,$2,'Fixture Owner','owner','test-only',TRUE,NOW()) RETURNING id",
    )
    .bind(format!("91{}", &Uuid::new_v4().as_u128().to_string()[..10]))
    .bind(format!("{name}@example.invalid"))
    .fetch_one(db)
    .await
    .unwrap();
    let plant: Uuid = sqlx::query_scalar(
        "INSERT INTO rmc_plants(owner_id,name,code,latitude,longitude,address_line,city,state,pincode,contact_phone,is_active)
         VALUES($1,$2,$2,19,73,'Fixture address','Panvel','Maharashtra','410206','9000000000',TRUE) RETURNING id",
    )
    .bind(owner)
    .bind(name)
    .fetch_one(db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO plant_listing_requests(name,address,lat,lng,status,plant_id)
         VALUES($1,'Fixture address',19,73,'APPROVED',$2)",
    )
    .bind(name)
    .bind(plant)
    .execute(db)
    .await
    .unwrap();
    (owner, plant)
}

async fn reserve(
    db: &PgPool,
    owner: Uuid,
    plant: Uuid,
    sku: &str,
    key: &str,
    amount: i64,
) -> Result<Uuid, sqlx::Error> {
    let id = Uuid::new_v4();
    sqlx::query_scalar(
        "INSERT INTO commercial_live_orders(id,plant_id,payer_id,request_key,gateway_order_id,
         catalog_version,sku,amount_minor,seller_name,seller_address,tax_mode,billing_name,
         billing_address,billing_email,billing_phone,terms_version,terms_url,refund_url)
         VALUES($1,$2,$3,$4,$5,1,$6,$7,'Fixture Seller','Fixture seller address','UNREGISTERED_APPROVED',
         'Fixture Buyer','Fixture buyer address','buyer@example.invalid','919000000001',
         'fixture-v1','https://trackmyrmc.com/terms','https://trackmyrmc.com/refunds') RETURNING id",
    )
    .bind(id)
    .bind(plant)
    .bind(owner)
    .bind(key)
    .bind(format!("trmc_live_{}", id.simple()))
    .bind(sku)
    .bind(amount)
    .fetch_one(db)
    .await
}

async fn verify(db: &PgPool, id: Uuid, payment: &str) -> Result<Uuid, sqlx::Error> {
    sqlx::query_scalar("SELECT commercial_live_post_verified($1,$2)")
        .bind(id)
        .bind(payment)
        .fetch_one(db)
        .await
}

async fn annual(db: &PgPool, plant: Uuid) -> bool {
    sqlx::query_scalar("SELECT commercial_annual_allowed($1)")
        .bind(plant)
        .fetch_one(db)
        .await
        .unwrap()
}

#[sqlx::test]
async fn verified_payment_posts_once_and_preserves_exact_entitlement(db: PgPool) {
    let (owner, plant) = fixture(&db, "LIVE-A").await;
    let (other_owner, other_plant) = fixture(&db, "LIVE-B").await;
    assert!(annual(&db, plant).await);
    assert!(reserve(&db, owner, plant, "ESSENTIAL_1M", "wrong", 999901)
        .await
        .is_err());
    let first = reserve(&db, owner, plant, "ESSENTIAL_1M", "monthly", 999900)
        .await
        .unwrap();
    assert!(
        reserve(&db, owner, plant, "ENTERPRISE_12M", "blocked", 7999900)
            .await
            .is_err()
    );
    assert_eq!(verify(&db, first, "101").await.unwrap(), first);
    assert_eq!(verify(&db, first, "101").await.unwrap(), first);
    assert!(verify(&db, first, "102").await.is_err());
    assert!(!annual(&db, plant).await);
    assert!(annual(&db, other_plant).await);
    let snapshot: Value =
        sqlx::query_scalar("SELECT snapshot FROM commercial_live_invoices WHERE order_id=$1")
            .bind(first)
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(snapshot["total_minor"], 999900);
    assert_eq!(snapshot["gst_minor"], 0);
    assert_eq!(snapshot["document_type"], "COMMERCIAL_INVOICE");
    let counts: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM commercial_live_invoices WHERE order_id=$1),
                (SELECT count(*) FROM commercial_live_outbox WHERE order_id=$1),
                (SELECT count(*) FROM commercial_live_entitlements WHERE order_id=$1)",
    )
    .bind(first)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(counts, (1, 1, 1));
    let renewal = reserve(&db, owner, plant, "ENTERPRISE_12M", "renewal", 7999900)
        .await
        .unwrap();
    verify(&db, renewal, "103").await.unwrap();
    let contiguous: bool = sqlx::query_scalar(
        "SELECT a.ends_at=b.starts_at FROM commercial_live_entitlements a
         JOIN commercial_live_entitlements b ON b.order_id=$2 WHERE a.order_id=$1",
    )
    .bind(first)
    .bind(renewal)
    .fetch_one(&db)
    .await
    .unwrap();
    assert!(contiguous);
    // A scheduled annual renewal must not authorize cross-role access early.
    assert!(!annual(&db, plant).await);
    let annual_order = reserve(
        &db,
        other_owner,
        other_plant,
        "ENTERPRISE_12M",
        "annual",
        7999900,
    )
    .await
    .unwrap();
    verify(&db, annual_order, "104").await.unwrap();
    assert!(annual(&db, other_plant).await);
    sqlx::query("UPDATE commercial_live_entitlements SET refund_review=TRUE WHERE order_id=$1")
        .bind(annual_order)
        .execute(&db)
        .await
        .unwrap();
    assert!(!annual(&db, other_plant).await);
    assert!(sqlx::query(
        "UPDATE commercial_live_invoices SET snapshot='{}'::jsonb WHERE order_id=$1"
    )
    .bind(first)
    .execute(&db)
    .await
    .is_err());
    assert!(
        sqlx::query("UPDATE commercial_live_orders SET amount_minor=100 WHERE id=$1")
            .bind(first)
            .execute(&db)
            .await
            .is_err()
    );
}

#[sqlx::test]
async fn live_promotion_preserves_paid_days_and_cycle_identity(db: PgPool) {
    let (owner, plant) = fixture(&db, "PROMO-LIVE").await;
    let first = reserve(&db, owner, plant, "PROMOTION_15D", "promo15", 89900)
        .await
        .unwrap();
    verify(&db, first, "201").await.unwrap();
    assert!(reserve(&db, owner, plant, "PROMOTION_15D", "repeat", 89900)
        .await
        .is_err());
    let second = reserve(&db, owner, plant, "PROMOTION_7D", "promo7", 49900)
        .await
        .unwrap();
    verify(&db, second, "202").await.unwrap();
    let third = reserve(&db, owner, plant, "PROMOTION_30D", "promo30", 149900)
        .await
        .unwrap();
    verify(&db, third, "203").await.unwrap();
    let total_days: i32 = sqlx::query_scalar(
        "SELECT EXTRACT(EPOCH FROM (MAX(ends_at)-MIN(starts_at)))::bigint/86400
         FROM commercial_live_entitlements WHERE plant_id=$1",
    )
    .bind(plant)
    .fetch_one(&db)
    .await
    .map(|days: i64| days as i32)
    .unwrap();
    assert_eq!(total_days, 52);
    let renewed = reserve(&db, owner, plant, "PROMOTION_15D", "next-cycle", 89900)
        .await
        .unwrap();
    verify(&db, renewed, "204").await.unwrap();
    let cycle: i64 = sqlx::query_scalar(
        "SELECT c.cycle_number FROM plant_promotion_cycle_purchases c
         JOIN commercial_live_entitlements e ON e.payment_id=c.payment_id WHERE e.order_id=$1",
    )
    .bind(renewed)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(cycle, 2);
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM commercial_cashfree_sandbox_orders WHERE plant_id=$1",
    )
    .bind(plant)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(count, 0);
}

#[sqlx::test]
async fn staff_cannot_create_live_commercial_orders(db: PgPool) {
    let (owner, plant) = fixture(&db, "LIVE-OWNER-GUARD").await;
    let staff: Uuid = sqlx::query_scalar(
        "INSERT INTO users(phone,email,full_name,role,hashed_password,is_active,work_email_verified_at)
         VALUES($1,'guard-staff@example.invalid','Fixture Staff','accountant','test-only',TRUE,NOW()) RETURNING id",
    )
    .bind(format!("91{}", &Uuid::new_v4().as_u128().to_string()[..10]))
    .fetch_one(&db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO plant_staff(plant_id,user_id,role,is_active,employment_status)
         VALUES($1,$2,'accountant',TRUE,'ACTIVE')",
    )
    .bind(plant)
    .bind(staff)
    .execute(&db)
    .await
    .unwrap();
    let staff_result = reserve(&db, staff, plant, "ESSENTIAL_1M", "staff", 999900).await;
    assert!(staff_result.is_err());
    let owner_result = reserve(&db, owner, plant, "ESSENTIAL_1M", "owner", 999900).await;
    assert!(owner_result.is_ok());
}

#[sqlx::test]
async fn annual_launch_policy_requires_current_verified_annual_period(db: PgPool) {
    let (owner, plant) = fixture(&db, "STRICT-ANNUAL").await;
    let (_, unpaid_plant) = fixture(&db, "STRICT-UNPAID").await;
    assert!(annual(&db, unpaid_plant).await);
    sqlx::query(
        "UPDATE commercial_access_policy SET annual_required=TRUE,activated_at=clock_timestamp()
         WHERE singleton",
    )
    .execute(&db)
    .await
    .unwrap();
    assert!(!annual(&db, plant).await);
    assert!(!annual(&db, unpaid_plant).await);
    let order = reserve(&db, owner, plant, "ENTERPRISE_12M", "annual", 7999900)
        .await
        .unwrap();
    verify(&db, order, "501").await.unwrap();
    assert!(annual(&db, plant).await);
    assert!(!annual(&db, unpaid_plant).await);
    sqlx::query("UPDATE commercial_live_entitlements SET refund_review=TRUE WHERE order_id=$1")
        .bind(order)
        .execute(&db)
        .await
        .unwrap();
    assert!(!annual(&db, plant).await);
}

#[sqlx::test]
async fn refund_instruction_requires_verified_payment_and_dual_control(db: PgPool) {
    let (owner, plant) = fixture(&db, "REFUND-INSTRUCTION").await;
    let (reviewer, _) = fixture(&db, "REFUND-REVIEWER").await;
    let order = reserve(&db, owner, plant, "ESSENTIAL_1M", "refund", 999900)
        .await
        .unwrap();
    let gateway = format!("trmc_live_{}", order.simple());
    let id = Uuid::new_v4();
    let insert = "INSERT INTO commercial_refund_requests
        (id,live_order_id,gateway_order_id,payment_id,merchant_refund_id,amount_minor,reason,requested_by)
        VALUES($1,$2,$3,'901',$4,$5,'Synthetic refund reason',$6)";
    let pending = sqlx::query(insert)
        .bind(id)
        .bind(order)
        .bind(&gateway)
        .bind(format!("tmr{}", id.simple()))
        .bind(100_i64)
        .bind(owner)
        .execute(&db)
        .await;
    assert!(pending.is_err());
    verify(&db, order, "901").await.unwrap();
    let excessive = sqlx::query(insert)
        .bind(id)
        .bind(order)
        .bind(&gateway)
        .bind(format!("tmr{}", id.simple()))
        .bind(999901_i64)
        .bind(owner)
        .execute(&db)
        .await;
    assert!(excessive.is_err());
    sqlx::query(insert)
        .bind(id)
        .bind(order)
        .bind(&gateway)
        .bind(format!("tmr{}", id.simple()))
        .bind(100_i64)
        .bind(owner)
        .execute(&db)
        .await
        .unwrap();
    let duplicate = Uuid::new_v4();
    let second = sqlx::query(insert)
        .bind(duplicate)
        .bind(order)
        .bind(&gateway)
        .bind(format!("tmr{}", duplicate.simple()))
        .bind(100_i64)
        .bind(owner)
        .execute(&db)
        .await;
    assert!(second.is_err());
    let approve = "UPDATE commercial_refund_requests SET status='SUBMITTING',
        decided_by=$2,decision_reason='Synthetic approved refund',decided_at=NOW() WHERE id=$1";
    let self_approval = sqlx::query(approve).bind(id).bind(owner).execute(&db).await;
    assert!(self_approval.is_err());
    sqlx::query(approve)
        .bind(id)
        .bind(reviewer)
        .execute(&db)
        .await
        .unwrap();
    let mutation =
        sqlx::query("UPDATE commercial_refund_requests SET amount_minor=200 WHERE id=$1")
            .bind(id)
            .execute(&db)
            .await;
    assert!(mutation.is_err());
    let unverified_success =
        sqlx::query("UPDATE commercial_refund_requests SET status='SUCCESS' WHERE id=$1")
            .bind(id)
            .execute(&db)
            .await;
    assert!(unverified_success.is_err());
    sqlx::query(
        "UPDATE commercial_refund_requests SET status='SUCCESS',provider_status='SUCCESS',
        provider_refund_id='902' WHERE id=$1",
    )
    .bind(id)
    .execute(&db)
    .await
    .unwrap();
    let reversal =
        sqlx::query("UPDATE commercial_refund_requests SET status='PENDING' WHERE id=$1")
            .bind(id)
            .execute(&db)
            .await;
    assert!(reversal.is_err());
    let invoice: i64 =
        sqlx::query_scalar("SELECT count(*) FROM commercial_live_invoices WHERE order_id=$1")
            .bind(order)
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(invoice, 1);
}

#[sqlx::test]
async fn razorpay_test_ledger_cannot_change_live_entitlements(db: PgPool) {
    let (owner, plant) = fixture(&db, "RAZORPAY-TEST").await;
    let id = Uuid::new_v4();
    let request = Uuid::new_v4();
    let insert = "INSERT INTO commercial_razorpay_test_orders
        (id,plant_id,payer_id,request_key,catalog_version,sku,amount_minor,receipt)
        VALUES($1,$2,$3,$4,1,'ESSENTIAL_1M',$5,$6)";
    let wrong = sqlx::query(insert)
        .bind(id)
        .bind(plant)
        .bind(owner)
        .bind(request)
        .bind(100_i64)
        .bind(format!("rzpt_{}", id.simple()))
        .execute(&db)
        .await;
    assert!(wrong.is_err());
    sqlx::query(insert)
        .bind(id)
        .bind(plant)
        .bind(owner)
        .bind(request)
        .bind(999900_i64)
        .bind(format!("rzpt_{}", id.simple()))
        .execute(&db)
        .await
        .unwrap();
    let duplicate = Uuid::new_v4();
    assert!(sqlx::query(insert)
        .bind(duplicate)
        .bind(plant)
        .bind(owner)
        .bind(Uuid::new_v4())
        .bind(999900_i64)
        .bind(format!("rzpt_{}", duplicate.simple()))
        .execute(&db)
        .await
        .is_err());
    sqlx::query(
        "UPDATE commercial_razorpay_test_orders SET status='PENDING',
        provider_order_id='order_Fixture' WHERE id=$1",
    )
    .bind(id)
    .execute(&db)
    .await
    .unwrap();
    sqlx::query(
        "UPDATE commercial_razorpay_test_orders SET status='VERIFIED',
        provider_payment_id='pay_Fixture',verified_at=NOW() WHERE id=$1",
    )
    .bind(id)
    .execute(&db)
    .await
    .unwrap();
    let changed =
        sqlx::query("UPDATE commercial_razorpay_test_orders SET amount_minor=100 WHERE id=$1")
            .bind(id)
            .execute(&db)
            .await;
    assert!(changed.is_err());
    let live: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM commercial_live_orders WHERE plant_id=$1),
                (SELECT count(*) FROM commercial_live_entitlements WHERE plant_id=$1),
                (SELECT count(*) FROM commercial_live_invoices i JOIN commercial_live_orders o ON o.id=i.order_id WHERE o.plant_id=$1)",
    )
    .bind(plant)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(live, (0, 0, 0));
}

#[sqlx::test]
async fn live_provider_binding_rejects_cross_gateway_payments(db: PgPool) {
    let (owner, plant) = fixture(&db, "LIVE-RAZORPAY").await;
    let id = Uuid::new_v4();
    let receipt = format!("rzl_{}", id.simple());
    sqlx::query(
        "INSERT INTO commercial_live_orders(id,plant_id,payer_id,request_key,gateway_order_id,
         catalog_version,sku,amount_minor,seller_name,seller_address,tax_mode,billing_name,
         billing_address,billing_email,billing_phone,terms_version,terms_url,refund_url)
         VALUES($1,$2,$3,'razorpay-live-fixture',$4,1,'ESSENTIAL_1M',999900,
         'Fixture Seller','Fixture seller address','UNREGISTERED_APPROVED','Fixture Buyer',
         'Fixture buyer address','buyer@example.invalid','919000000001','fixture-v1',
         'https://trackmyrmc.com/terms','https://trackmyrmc.com/refund-policy')",
    )
    .bind(id)
    .bind(plant)
    .bind(owner)
    .bind(&receipt)
    .execute(&db)
    .await
    .unwrap();
    assert!(verify(&db, id, "pay_Fixture1").await.is_err());
    sqlx::query("UPDATE commercial_live_orders SET session_id='order_Fixture1' WHERE id=$1")
        .bind(id)
        .execute(&db)
        .await
        .unwrap();
    assert!(verify(&db, id, "12345").await.is_err());
    assert_eq!(verify(&db, id, "pay_Fixture1").await.unwrap(), id);
    assert_eq!(verify(&db, id, "pay_Fixture1").await.unwrap(), id);
    assert!(verify(&db, id, "pay_Fixture2").await.is_err());
    let snapshot: Value =
        sqlx::query_scalar("SELECT snapshot FROM commercial_live_invoices WHERE order_id=$1")
            .bind(id)
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(snapshot["payment_provider"], "razorpay");
    assert_eq!(snapshot["provider_order_id"], "order_Fixture1");
    assert_eq!(snapshot["payment_id"], "pay_Fixture1");
    assert_eq!(snapshot["total_minor"], 999900);
    assert!(
        sqlx::query("UPDATE commercial_live_orders SET session_id='order_Other' WHERE id=$1")
            .bind(id)
            .execute(&db)
            .await
            .is_err()
    );
    assert!(sqlx::query(
        "UPDATE commercial_live_orders SET gateway_order_id='trmc_live_other' WHERE id=$1"
    )
    .bind(id)
    .execute(&db)
    .await
    .is_err());
    let refund_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO commercial_refund_requests
         (id,live_order_id,gateway_order_id,payment_id,merchant_refund_id,amount_minor,reason,requested_by)
         VALUES($1,$2,$3,'pay_Fixture1',$4,100,'Synthetic provider-bound refund',$5)",
    )
    .bind(refund_id)
    .bind(id)
    .bind(&receipt)
    .bind(format!("tmr{}", refund_id.simple()))
    .bind(owner)
    .execute(&db)
    .await
    .unwrap();
    let (count, provider): (i64, String) = sqlx::query_as(
        "SELECT count(*),min(payment_id) FROM commercial_refund_requests WHERE gateway_order_id=$1",
    )
    .bind(&receipt)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(count, 1);
    assert_eq!(provider, "pay_Fixture1");
}

#[sqlx::test]
async fn webhook_inbox_deduplicates_and_bounds_retries(db: PgPool) {
    let digest = "a".repeat(64);
    let insert = "INSERT INTO commercial_razorpay_webhook_inbox
        (event_digest,event_type,provider_order_id)
        VALUES($1,'order.paid','order_Fixture') ON CONFLICT(event_digest) DO NOTHING";
    for expected in [1, 0] {
        let result = sqlx::query(insert)
            .bind(&digest)
            .execute(&db)
            .await
            .unwrap();
        assert_eq!(result.rows_affected(), expected);
    }
    assert!(sqlx::query(
        "UPDATE commercial_razorpay_webhook_inbox SET attempts=21 WHERE event_digest=$1"
    )
    .bind(&digest)
    .execute(&db)
    .await
    .is_err());
    sqlx::query("UPDATE commercial_razorpay_webhook_inbox SET attempts=20 WHERE event_digest=$1")
        .bind(&digest)
        .execute(&db)
        .await
        .unwrap();
    let exhausted: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM commercial_razorpay_webhook_exhausted WHERE event_digest=$1",
    )
    .bind(&digest)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(exhausted, 1);
    let entitlements: i64 = sqlx::query_scalar("SELECT count(*) FROM commercial_live_entitlements")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(entitlements, 0);
}

#[sqlx::test]
async fn failed_refund_recovery_requires_complete_terminal_evidence(db: PgPool) {
    let (owner, plant) = fixture(&db, "REFUND-RECOVERY").await;
    let (reviewer, _) = fixture(&db, "REFUND-RECOVERY-REVIEWER").await;
    let order = reserve(&db, owner, plant, "ENTERPRISE_12M", "recovery", 7999900)
        .await
        .unwrap();
    verify(&db, order, "991").await.unwrap();
    assert!(annual(&db, plant).await);
    let gateway = format!("trmc_live_{}", order.simple());
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO commercial_refund_requests
         (id,live_order_id,gateway_order_id,payment_id,merchant_refund_id,amount_minor,reason,requested_by)
         VALUES($1,$2,$3,'991',$4,100,'Synthetic recovery refund',$5)",
    )
    .bind(id)
    .bind(order)
    .bind(&gateway)
    .bind(format!("tmr{}", id.simple()))
    .bind(owner)
    .execute(&db)
    .await
    .unwrap();
    sqlx::query(
        "UPDATE commercial_refund_requests SET status='SUBMITTING',decided_by=$2,
         decision_reason='Synthetic approved refund',decided_at=NOW() WHERE id=$1",
    )
    .bind(id)
    .bind(reviewer)
    .execute(&db)
    .await
    .unwrap();
    sqlx::query("UPDATE commercial_live_entitlements SET refund_review=TRUE WHERE order_id=$1")
        .bind(order)
        .execute(&db)
        .await
        .unwrap();
    assert!(!annual(&db, plant).await);
    let release = "SELECT commercial_release_failed_refund_hold($1,$2)";
    let refs = vec!["992".to_owned()];
    let blocked: bool = sqlx::query_scalar(release)
        .bind(order)
        .bind(&refs)
        .fetch_one(&db)
        .await
        .unwrap();
    assert!(!blocked);
    sqlx::query(
        "UPDATE commercial_refund_requests SET status='FAILED',provider_status='FAILED',
         provider_refund_id='992' WHERE id=$1",
    )
    .bind(id)
    .execute(&db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO commercial_provider_exceptions
         (gateway_order_id,kind,provider_id,payment_id,amount_minor,provider_status,requires_review)
         VALUES($1,'REFUND','992','991',100,'FAILED',FALSE)",
    )
    .bind(&gateway)
    .execute(&db)
    .await
    .unwrap();
    let missing: bool = sqlx::query_scalar(release)
        .bind(order)
        .bind(Vec::<String>::new())
        .fetch_one(&db)
        .await
        .unwrap();
    assert!(!missing);
    let restored: bool = sqlx::query_scalar(release)
        .bind(order)
        .bind(&refs)
        .fetch_one(&db)
        .await
        .unwrap();
    assert!(restored);
    assert!(annual(&db, plant).await);
    let repeated: bool = sqlx::query_scalar(release)
        .bind(order)
        .bind(&refs)
        .fetch_one(&db)
        .await
        .unwrap();
    assert!(!repeated);
}

#[sqlx::test]
async fn full_unfulfilled_refund_releases_only_the_original_purchase_slot(db: PgPool) {
    let (owner, plant) = fixture(&db, "REFUNDED-UNFULFILLED").await;
    let id = reserve(&db, owner, plant, "ESSENTIAL_1M", "original", 999900)
        .await
        .unwrap();
    let close = "SELECT commercial_close_fully_refunded_unfulfilled($1,$2,$3)";
    let refs = vec!["993".to_owned()];
    let blocked: bool = sqlx::query_scalar(close)
        .bind(id)
        .bind("994")
        .bind(&refs)
        .fetch_one(&db)
        .await
        .unwrap();
    assert!(!blocked);
    sqlx::query(
        "INSERT INTO commercial_live_refunds
         (provider_refund_id,order_id,provider_payment_id,amount_minor,status)
         VALUES('993',$1,'994',999900,'SUCCESS')",
    )
    .bind(id)
    .execute(&db)
    .await
    .unwrap();
    let missing: bool = sqlx::query_scalar(close)
        .bind(id)
        .bind("994")
        .bind(Vec::<String>::new())
        .fetch_one(&db)
        .await
        .unwrap();
    assert!(!missing);
    let closed: bool = sqlx::query_scalar(close)
        .bind(id)
        .bind("994")
        .bind(&refs)
        .fetch_one(&db)
        .await
        .unwrap();
    assert!(closed);
    assert!(verify(&db, id, "994").await.is_err());
    let status: String =
        sqlx::query_scalar("SELECT status FROM commercial_live_orders WHERE id=$1")
            .bind(id)
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(status, "REFUNDED_UNFULFILLED");
    let counts: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM commercial_live_entitlements WHERE order_id=$1),
                (SELECT count(*) FROM commercial_live_invoices WHERE order_id=$1)",
    )
    .bind(id)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(counts, (0, 0));
    assert!(
        reserve(&db, owner, plant, "ESSENTIAL_1M", "replacement", 999900)
            .await
            .is_ok()
    );
}

#[sqlx::test]
async fn direct_annual_grant_is_unpaid_and_cannot_stack(db: PgPool) {
    let (owner, plant) = fixture(&db, "DIRECT-A").await;
    let admin: Uuid = sqlx::query_scalar(
        "INSERT INTO users(phone,email,full_name,role,hashed_password,is_active)
         VALUES('919876543201','credit@example.invalid','Test Admin','central_admin','test-only',TRUE)
         RETURNING id",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    let grant = |actor: Uuid, version: i64| {
        sqlx::query_scalar::<_, Option<Uuid>>(
            "SELECT grant_direct_plan($1,$2,$3,'ENTERPRISE_12M',$4,'Approved credit terms')",
        )
        .bind(plant)
        .bind(owner)
        .bind(actor)
        .bind(version)
        .fetch_one(&db)
    };
    assert!(grant(owner, 1).await.unwrap().is_none());
    assert!(grant(admin, 0).await.unwrap().is_none());
    let sub = grant(admin, 1).await.unwrap().unwrap();
    assert!(grant(admin, 1).await.unwrap().is_none());
    assert!(annual(&db, plant).await);
    let due: bool = sqlx::query_scalar(
        "SELECT d.amount_minor=7999900 AND d.collected_at IS NULL
           AND EXISTS(SELECT 1 FROM commercial_renewal_expiries e
                      WHERE e.plant_id=d.plant_id AND e.expiry=s.current_period_end)
           AND (s.current_period_start AT TIME ZONE 'Asia/Kolkata')+interval '12 months'
             = (s.current_period_end AT TIME ZONE 'Asia/Kolkata')
           AND NOT EXISTS(SELECT 1 FROM plant_plan_payments WHERE plant_id=d.plant_id)
         FROM admin_direct_plans d JOIN plant_plan_subscriptions s ON s.id=d.subscription_id
         WHERE d.subscription_id=$1",
    )
    .bind(sub)
    .fetch_one(&db)
    .await
    .unwrap();
    assert!(due);
    sqlx::query("UPDATE plant_plan_subscriptions SET status='CANCELLED' WHERE id=$1")
        .bind(sub)
        .execute(&db)
        .await
        .unwrap();
    assert!(!annual(&db, plant).await);
}
