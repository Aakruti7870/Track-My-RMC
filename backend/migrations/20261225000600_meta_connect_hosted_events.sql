-- Signed new-app Hosted Embedded Signup evidence, not a tenant binding.
CREATE TABLE meta_connect_hosted_events (
    waba_id TEXT NOT NULL CHECK (waba_id ~ '^[0-9]{1,32}$'),
    owner_business_id TEXT NOT NULL CHECK (owner_business_id ~ '^[0-9]{1,32}$'),
    provider_timestamp BIGINT NOT NULL CHECK (provider_timestamp > 0),
    received_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (waba_id,owner_business_id,provider_timestamp)
);
CREATE INDEX meta_connect_hosted_events_received_idx ON meta_connect_hosted_events(received_at);
