-- Isolated synthetic review sends and signed status evidence. No inbound text or recipient stored.
CREATE TABLE meta_connect_review_sends (
    attempt_id UUID PRIMARY KEY,
    waba_id TEXT NOT NULL CHECK (waba_id ~ '^[0-9]{1,32}$'),
    phone_number_id TEXT NOT NULL CHECK (phone_number_id ~ '^[0-9]{1,32}$'),
    message_id TEXT UNIQUE CHECK (message_id IS NULL OR length(message_id) BETWEEN 7 AND 512),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp()
);

CREATE INDEX meta_connect_review_sends_created_idx ON meta_connect_review_sends(created_at);

CREATE TABLE meta_connect_review_receipts (
    attempt_id UUID NOT NULL REFERENCES meta_connect_review_sends(attempt_id) ON DELETE CASCADE,
    message_id TEXT NOT NULL CHECK (length(message_id) BETWEEN 7 AND 512),
    status TEXT NOT NULL CHECK (status IN ('sent','delivered','read','failed')),
    provider_timestamp BIGINT NOT NULL CHECK (provider_timestamp > 0),
    received_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (attempt_id,message_id,status)
);
