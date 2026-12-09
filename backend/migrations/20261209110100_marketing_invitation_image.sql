-- Image invitation asset is pinned at campaign creation; no arbitrary URL.
ALTER TABLE admin_marketing_campaign_drafts
    ADD COLUMN image_media_id VARCHAR(32)
        CHECK (image_media_id ~ '^[0-9]{1,32}$');
