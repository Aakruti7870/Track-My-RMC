//! Order-independent, one-time invitations on the existing marketing worker.
use super::whatsapp_service::{require_template_contract, TemplateContract, WhatsAppService};
use crate::{error::AppError, state::AppState};
use sqlx::PgPool;
use uuid::Uuid;

async fn eligible(
    db: &PgPool,
    id: Uuid,
    sender: &str,
    secondary: bool,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS(
          SELECT 1 FROM plant_customer_contacts c
          JOIN dispatch_whatsapp_plant_settings p USING (plant_id)
          WHERE c.id=$1 AND c.invite_status='sending' AND c.sender_phone_id=$2
            AND c.consent_at > now()-interval '24 hours' AND p.enabled AND p.marketing_enabled
            AND NOT EXISTS (SELECT 1 FROM whatsapp_marketing_opt_outs o WHERE o.phone_e164=c.phone_e164)
            AND (NOT $3 OR EXISTS (
              SELECT 1 FROM admin_marketing_contacts a WHERE a.phone_e164=c.phone_e164
                AND a.consent_status='OPTED_IN' AND a.consent_sender_phone_id=$2
                AND a.consent_recorded_at IS NOT NULL)))"
    ).bind(id).bind(sender).bind(secondary).fetch_one(db).await
}

async fn reserve(db: &PgPool, id: Uuid) -> Result<bool, sqlx::Error> {
    // Compete with dispatch and other plants for the same unique first contact.
    sqlx::query_scalar(
        "INSERT INTO dispatch_whatsapp_marketing_first_touch(phone_e164,plant_id)
         SELECT c.phone_e164,c.plant_id FROM plant_customer_contacts c
         WHERE c.id=$1 AND c.invite_status='sending' AND NOT EXISTS(
           SELECT 1 FROM dispatch_whatsapp_marketing_cooldowns d
           WHERE d.plant_id=c.plant_id AND d.phone_e164=c.phone_e164
             AND d.reserved_at>=now()-interval '30 days')
         ON CONFLICT(phone_e164) DO NOTHING RETURNING true",
    )
    .bind(id)
    .fetch_optional(db)
    .await
    .map(|r| r.unwrap_or(false))
}

pub(super) async fn tick(
    state: &AppState,
    sender: &str,
    secondary: bool,
    template: &str,
    locale: &str,
) -> Result<(), AppError> {
    let db = &state.db;
    sqlx::query("UPDATE plant_customer_contacts SET invite_status=CASE WHEN invite_status='sending'
                THEN 'uncertain' ELSE 'skipped' END
              WHERE (invite_status='sending' AND attempted_at<now()-interval '5 minutes')
                 OR (invite_status='pending' AND (consent_at<=now()-interval '24 hours' OR sender_phone_id<>$1))")
        .bind(sender).execute(db).await?;
    let pending: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM plant_customer_contacts WHERE invite_status='pending')",
    )
    .fetch_one(db)
    .await?;
    if !pending {
        return Ok(());
    }
    let Some(waba) = state
        .config
        .crm_meta_waba_id()
        .map_err(AppError::Forbidden)?
    else {
        return Ok(());
    };
    require_template_contract(
        state,
        &waba,
        template,
        locale,
        "MARKETING",
        TemplateContract::AppInvite,
    )
    .await?;
    let service = WhatsAppService::new(
        state.config.meta_whatsapp_token.clone(),
        Some(sender.to_owned()),
        state.config.meta_graph_api_version.clone(),
    );
    let rows: Vec<(Uuid, String)> = sqlx::query_as(
        "UPDATE plant_customer_contacts SET invite_status='sending', attempted_at=now()
         WHERE id IN (SELECT id FROM plant_customer_contacts WHERE invite_status='pending'
           AND sender_phone_id=$1 ORDER BY consent_at LIMIT 2 FOR UPDATE SKIP LOCKED)
         RETURNING id,phone_e164",
    )
    .bind(sender)
    .fetch_all(db)
    .await?;
    for (id, phone) in rows {
        let (status, message) = if eligible(db, id, sender, secondary).await?
            && reserve(db, id).await?
            && eligible(db, id, sender, secondary).await?
        {
            match service.send_app_promotion_template(&phone).await {
                Ok(message) => ("accepted", Some(message)),
                Err(reason) if reason.starts_with("marketing_provider_http_4") => ("failed", None),
                Err(_) => ("uncertain", None),
            }
        } else {
            ("skipped", None)
        };
        sqlx::query(
            "UPDATE plant_customer_contacts SET invite_status=$2,provider_message_id=$3
                     WHERE id=$1 AND invite_status='sending'",
        )
        .bind(id)
        .bind(status)
        .bind(message)
        .execute(db)
        .await?;
    }
    Ok(())
}

pub(super) async fn receipt(
    db: &PgPool,
    provider: &str,
    status: &str,
    sender: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE plant_customer_contacts SET invite_status=$2
      WHERE provider_message_id=$1 AND sender_phone_id=$3 AND (
        ($2='sent' AND invite_status='accepted') OR
        ($2 IN ('failed','delivered') AND invite_status IN ('accepted','sent')) OR
        ($2='read' AND invite_status IN ('accepted','sent','delivered')))",
    )
    .bind(provider)
    .bind(status)
    .bind(sender)
    .execute(db)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::whatsapp_service::supports_template_contract;
    use serde_json::json;

    #[test]
    fn requires_trackmyrmc_download_button() {
        let mut template = json!({"components":[{"type":"BODY","text":"Download TrackMyRMC"},
            {"type":"BUTTONS","buttons":[{"type":"URL","text":"Download","url":"https://example.org"}]}]});
        assert!(!supports_template_contract(
            &template,
            TemplateContract::AppInvite
        ));
        template["components"][1]["buttons"][0]["url"] =
            json!("https://play.google.com/store/apps/details?id=com.trackmyrmc.concreteking");
        assert!(supports_template_contract(
            &template,
            TemplateContract::AppInvite
        ));
    }

    #[sqlx::test]
    async fn sender_scope_stop_first_touch_and_receipts(db: PgPool) {
        let plant:Uuid=sqlx::query_scalar(
            "WITH actor AS (INSERT INTO users(phone,hashed_password,full_name,role)
              VALUES('fixture-owner','unused','Owner','owner') RETURNING id)
             INSERT INTO rmc_plants(owner_id,name,code,latitude,longitude,address_line,city,state,pincode,contact_phone)
             SELECT id,'Test','TEST',19,73,'Test','Panvel','MH','410206','000' FROM actor RETURNING id"
        ).fetch_one(&db).await.unwrap();
        sqlx::query("INSERT INTO dispatch_whatsapp_plant_settings(plant_id,enabled,marketing_enabled) VALUES($1,true,true)").bind(plant).execute(&db).await.unwrap();
        let id:Uuid=sqlx::query_scalar(
            "INSERT INTO plant_customer_contacts(plant_id,name,phone_e164,consent_at,sender_phone_id,invite_status)
             VALUES($1,'Customer','+919000000003',now(),'123','sending') RETURNING id"
        ).bind(plant).fetch_one(&db).await.unwrap();
        assert!(!eligible(&db, id, "123", true).await.unwrap());
        assert!(!eligible(&db, id, "456", false).await.unwrap());
        assert!(eligible(&db, id, "123", false).await.unwrap());
        assert!(reserve(&db, id).await.unwrap());
        assert!(!reserve(&db, id).await.unwrap());
        sqlx::query("INSERT INTO whatsapp_marketing_opt_outs(phone_e164,source) VALUES('+919000000003','whatsapp_stop')").execute(&db).await.unwrap();
        assert!(!eligible(&db, id, "123", false).await.unwrap());
        sqlx::query("UPDATE plant_customer_contacts SET provider_message_id='wamid.test',invite_status='accepted' WHERE id=$1").bind(id).execute(&db).await.unwrap();
        for (status, sender) in [
            ("read", "456"),
            ("delivered", "123"),
            ("failed", "123"),
            ("sent", "123"),
        ] {
            receipt(&db, "wamid.test", status, sender).await.unwrap();
        }
        let status: String =
            sqlx::query_scalar("SELECT invite_status FROM plant_customer_contacts WHERE id=$1")
                .bind(id)
                .fetch_one(&db)
                .await
                .unwrap();
        assert_eq!(status, "delivered");
    }
}
