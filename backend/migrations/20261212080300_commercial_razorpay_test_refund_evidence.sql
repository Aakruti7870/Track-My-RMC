-- Independent test-mode refund evidence. No live commercial table is writable
-- by the test acceptance routes; the original captured test order is immutable.
CREATE TABLE commercial_razorpay_test_refund_evidence (
    order_id UUID PRIMARY KEY REFERENCES commercial_razorpay_test_orders(id) ON DELETE RESTRICT,
    provider_payment_id TEXT NOT NULL CHECK (provider_payment_id ~ '^pay_[A-Za-z0-9]{1,80}$'),
    amount_minor BIGINT NOT NULL CHECK (amount_minor BETWEEN 100 AND 100000000),
    provider_refund_ids TEXT[] NOT NULL CHECK (cardinality(provider_refund_ids) BETWEEN 1 AND 100),
    verified_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp()
);
CREATE FUNCTION commercial_test_refund_evidence_guard() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP<>'INSERT' THEN
        RAISE EXCEPTION 'Immutable test refund evidence' USING ERRCODE='23514';
    END IF;
    IF NOT EXISTS(SELECT 1 FROM commercial_razorpay_test_orders o WHERE o.id=NEW.order_id
        AND o.status='VERIFIED' AND o.provider_payment_id=NEW.provider_payment_id
        AND o.amount_minor=NEW.amount_minor) OR EXISTS(
          SELECT 1 FROM unnest(NEW.provider_refund_ids) AS r(id)
          WHERE id IS NULL OR id !~ '^rfnd_[A-Za-z0-9]{1,80}$')
        OR cardinality(NEW.provider_refund_ids)<>(SELECT count(DISTINCT id) FROM unnest(NEW.provider_refund_ids) AS r(id))
    THEN RAISE EXCEPTION 'Invalid test refund evidence' USING ERRCODE='23514'; END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER commercial_test_refund_evidence_identity
    BEFORE INSERT OR UPDATE OR DELETE ON commercial_razorpay_test_refund_evidence
    FOR EACH ROW EXECUTE FUNCTION commercial_test_refund_evidence_guard();
