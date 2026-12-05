CREATE TABLE plant_owner_welcome_email_receipts (
    event_id VARCHAR(128) PRIMARY KEY,
    provider_email_id UUID NOT NULL,
    event_type TEXT NOT NULL CHECK (event_type IN ('delivered', 'bounced')),
    occurred_at TIMESTAMPTZ NOT NULL,
    received_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp()
);

CREATE INDEX plant_owner_welcome_email_receipts_message_idx
    ON plant_owner_welcome_email_receipts (provider_email_id, occurred_at DESC);
