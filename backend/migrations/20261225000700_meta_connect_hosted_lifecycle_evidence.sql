-- Distinguish signed lifecycle evidence from hosted signup evidence.
-- Existing rows were accepted only for PARTNER_ADDED.
ALTER TABLE meta_connect_hosted_events
    ADD COLUMN event_kind TEXT NOT NULL DEFAULT 'PARTNER_ADDED'
        CHECK (event_kind IN ('PARTNER_ADDED','PARTNER_REMOVED','PARTNER_APP_UNINSTALLED'));
ALTER TABLE meta_connect_hosted_events
    DROP CONSTRAINT meta_connect_hosted_events_pkey,
    ADD PRIMARY KEY (waba_id,owner_business_id,provider_timestamp,event_kind);
