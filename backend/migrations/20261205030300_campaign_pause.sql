ALTER TABLE admin_marketing_campaign_drafts
    DROP CONSTRAINT admin_marketing_campaign_status_check,
    ADD CONSTRAINT admin_marketing_campaign_status_check
        CHECK (status IN ('DRAFT','APPROVED','SENDING','PAUSED','FINISHED','CANCELLED'));
