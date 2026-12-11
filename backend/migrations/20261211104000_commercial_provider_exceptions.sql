-- Provider-sourced risk evidence is separate from service invoices and
-- customer concrete-order billing. A chargeback is not a refund instruction.
CREATE TABLE commercial_provider_exceptions (
    gateway_order_id TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('REFUND','DISPUTE')),
    provider_id TEXT NOT NULL,
    payment_id TEXT NOT NULL,
    amount_minor BIGINT NOT NULL CHECK (amount_minor>0),
    provider_status TEXT NOT NULL CHECK (length(provider_status) BETWEEN 1 AND 100),
    respond_by TEXT CHECK (length(respond_by)<=100),
    requires_review BOOLEAN NOT NULL,
    last_checked_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY(kind,provider_id)
);
CREATE INDEX commercial_provider_exceptions_order ON commercial_provider_exceptions(gateway_order_id);
CREATE FUNCTION commercial_provider_exception_guard() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NOT EXISTS(SELECT 1 FROM commercial_live_orders o WHERE o.gateway_order_id=NEW.gateway_order_id)
        AND NOT EXISTS(SELECT 1 FROM commercial_registration_orders o WHERE o.gateway_order_id=NEW.gateway_order_id) THEN
        RAISE EXCEPTION 'Unknown commercial provider order' USING ERRCODE='23514';
    END IF;
    IF TG_OP='UPDATE' AND (NEW.gateway_order_id,NEW.kind,NEW.provider_id,NEW.payment_id,NEW.amount_minor)
        IS DISTINCT FROM (OLD.gateway_order_id,OLD.kind,OLD.provider_id,OLD.payment_id,OLD.amount_minor) THEN
        RAISE EXCEPTION 'Provider exception identity is immutable' USING ERRCODE='23514';
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER commercial_provider_exception_identity BEFORE INSERT OR UPDATE ON commercial_provider_exceptions
    FOR EACH ROW EXECUTE FUNCTION commercial_provider_exception_guard();

-- Acknowledgement records an authorized human review; it does not modify
-- provider outcomes, issue refunds or erase the underlying risk evidence.
CREATE TABLE commercial_provider_exception_reviews (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    gateway_order_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    provider_id TEXT NOT NULL,
    reviewed_status TEXT NOT NULL,
    outcome TEXT NOT NULL CHECK (outcome IN ('PROVIDER_ACTION_REQUIRED','FINANCE_ACTION_REQUIRED','RESOLVED_EXTERNALLY')),
    reason TEXT NOT NULL CHECK (length(btrim(reason)) BETWEEN 10 AND 500),
    reviewed_by UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    reviewed_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    FOREIGN KEY(kind,provider_id) REFERENCES commercial_provider_exceptions(kind,provider_id) ON DELETE RESTRICT
);
CREATE INDEX commercial_provider_exception_review_order ON commercial_provider_exception_reviews(gateway_order_id,reviewed_at DESC);
