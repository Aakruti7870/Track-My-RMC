-- Store only the signed event digest and provider identifiers. Never retain
-- the full webhook body, customer data, API credentials or signature.
CREATE TABLE commercial_razorpay_webhook_inbox (
    event_digest TEXT PRIMARY KEY CHECK (event_digest ~ '^[0-9a-f]{64}$'),
    event_type TEXT NOT NULL CHECK (event_type IN (
        'order.paid','payment.captured','payment.failed','refund.created',
        'refund.processed','refund.failed','payment.dispute.created',
        'payment.dispute.won','payment.dispute.lost','payment.dispute.closed',
        'payment.dispute.accepted','payment.dispute.under_review')),
    provider_order_id TEXT CHECK (provider_order_id ~ '^order_[A-Za-z0-9]{1,80}$'),
    provider_payment_id TEXT CHECK (provider_payment_id ~ '^pay_[A-Za-z0-9]{1,80}$'),
    attempts INTEGER NOT NULL DEFAULT 0 CHECK (attempts BETWEEN 0 AND 20),
    received_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    next_attempt_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    lease_token UUID,
    completed_at TIMESTAMPTZ,
    CHECK (provider_order_id IS NOT NULL OR provider_payment_id IS NOT NULL),
    CHECK (completed_at IS NULL OR lease_token IS NULL)
);
CREATE INDEX commercial_razorpay_webhook_due
    ON commercial_razorpay_webhook_inbox(next_attempt_at,received_at)
    WHERE completed_at IS NULL AND attempts < 20;

-- An exhausted event remains visible for operator review; never discard it
-- or change a paid entitlement on the strength of a webhook payload.
CREATE VIEW commercial_razorpay_webhook_exhausted AS
    SELECT event_digest,event_type,provider_order_id,provider_payment_id,
           attempts,received_at,next_attempt_at
    FROM commercial_razorpay_webhook_inbox
    WHERE completed_at IS NULL AND attempts=20
      AND next_attempt_at<=clock_timestamp();
