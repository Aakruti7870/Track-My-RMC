//! Offline PostgreSQL regression for the dual-WABA consent cutover.
use sqlx::PgPool;
use std::borrow::Cow;
use uuid::Uuid;

#[sqlx::test(migrations = false)]
async fn legacy_queue_is_paused_and_stop_invalidates_sender_consent(pool: PgPool) {
    let all = sqlx::migrate!("./migrations");
    let version = 20261209090000_i64;
    let baseline = sqlx::migrate::Migrator {
        migrations: Cow::Owned(
            all.iter()
                .filter(|m| m.version < version)
                .cloned()
                .collect(),
        ),
        ..sqlx::migrate!("./migrations")
    };
    baseline.run(&pool).await.unwrap();
    let actor: Uuid = sqlx::query_scalar(
        "INSERT INTO users(phone,hashed_password,full_name,role)
         VALUES('mkt-scope-fixture','unused','Fixture','customer') RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let channel: Uuid = sqlx::query_scalar(
        "INSERT INTO admin_marketing_segments(name,created_by)
         VALUES('Sender cutover fixture',$1) RETURNING id",
    )
    .bind(actor)
    .fetch_one(&pool)
    .await
    .unwrap();
    let contact: Uuid = sqlx::query_scalar(
        "INSERT INTO admin_marketing_contacts(phone_e164,consent_status,consent_evidence,consent_recorded_at)
         VALUES('+919000000001','OPTED_IN','Historical consent evidence',NOW()) RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let campaign: Uuid = sqlx::query_scalar(
        "INSERT INTO admin_marketing_campaign_drafts(segment_id,name,whatsapp_template,created_by,status)
         VALUES($1,'Historical queue','trackmyrmc_app_features',$2,'SENDING') RETURNING id",
    )
    .bind(channel)
    .bind(actor)
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO admin_marketing_deliveries(campaign_id,contact_id,status)
         VALUES($1,$2,'uncertain')",
    )
    .bind(campaign)
    .bind(contact)
    .execute(&pool)
    .await
    .unwrap();

    all.run(&pool).await.unwrap();
    let scope: Option<String> = sqlx::query_scalar(
        "SELECT consent_sender_phone_id FROM admin_marketing_contacts WHERE id=$1",
    )
    .bind(contact)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(scope.is_none());
    let state: (String, Option<String>, String) = sqlx::query_as(
        "SELECT k.status,k.sender_phone_id,d.status
         FROM admin_marketing_campaign_drafts k
         JOIN admin_marketing_deliveries d ON d.campaign_id=k.id WHERE k.id=$1",
    )
    .bind(campaign)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(state, ("PAUSED".to_owned(), None, "uncertain".to_owned()));

    // Existing image-less drafts remain valid after the additive migration.
    let image: Option<String> = sqlx::query_scalar(
        "SELECT image_media_id FROM admin_marketing_campaign_drafts WHERE id=$1",
    )
    .bind(campaign)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(image.is_none());
    assert!(sqlx::query(
        "UPDATE admin_marketing_campaign_drafts SET image_media_id='https://example.com/x' WHERE id=$1",
    )
    .bind(campaign)
    .execute(&pool)
    .await
    .is_err());
    sqlx::query("UPDATE admin_marketing_campaign_drafts SET image_media_id='123456' WHERE id=$1")
        .bind(campaign)
        .execute(&pool)
        .await
        .unwrap();

    sqlx::query("UPDATE admin_marketing_contacts SET consent_sender_phone_id='2002' WHERE id=$1")
        .bind(contact)
        .execute(&pool)
        .await
        .unwrap();
    let eligible: (bool, bool) = sqlx::query_as(
        "SELECT consent_sender_phone_id='1001',consent_sender_phone_id='2002'
         FROM admin_marketing_contacts WHERE id=$1",
    )
    .bind(contact)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(eligible, (false, true));

    sqlx::query(
        "UPDATE admin_marketing_contacts SET consent_status='OPTED_OUT',consent_recorded_at=NULL
         WHERE id=$1",
    )
    .bind(contact)
    .execute(&pool)
    .await
    .unwrap();
    let revoked: Option<String> = sqlx::query_scalar(
        "SELECT consent_sender_phone_id FROM admin_marketing_contacts WHERE id=$1",
    )
    .bind(contact)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(revoked.is_none());
    assert!(sqlx::query(
        "UPDATE admin_marketing_campaign_drafts SET sender_phone_id='2002' WHERE id=$1",
    )
    .bind(campaign)
    .execute(&pool)
    .await
    .is_err());
}
