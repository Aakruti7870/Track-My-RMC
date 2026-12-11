-- Refunds are financial instructions, separate from payment/refund evidence.
-- Exactly one open instruction per provider order, including registration.
CREATE TABLE commercial_refund_requests (
    id UUID PRIMARY KEY,
    live_order_id UUID REFERENCES commercial_live_orders(id) ON DELETE RESTRICT,
    registration_order_id UUID REFERENCES commercial_registration_orders(id) ON DELETE RESTRICT,
    gateway_order_id TEXT NOT NULL,
    payment_id TEXT NOT NULL CHECK (payment_id ~ '^[0-9]{1,100}$'),
    merchant_refund_id TEXT NOT NULL UNIQUE CHECK (merchant_refund_id ~ '^tmr[0-9a-f]{32}$'),
    amount_minor BIGINT NOT NULL CHECK (amount_minor BETWEEN 1 AND 100000000),
    reason TEXT NOT NULL CHECK (length(btrim(reason)) BETWEEN 10 AND 500),
    requested_by UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    requested_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    decided_by UUID REFERENCES users(id) ON DELETE RESTRICT,
    decision_reason TEXT CHECK (length(btrim(decision_reason)) BETWEEN 10 AND 500),
    decided_at TIMESTAMPTZ,
    status TEXT NOT NULL DEFAULT 'REQUESTED' CHECK (status IN
      ('REQUESTED','DECLINED','SUBMITTING','UNCERTAIN','PENDING','SUCCESS','FAILED','CANCELLED','REJECTED')),
    provider_refund_id TEXT UNIQUE,
    provider_status TEXT,
    refund_arn TEXT,
    last_checked_at TIMESTAMPTZ,
    CHECK ((live_order_id IS NOT NULL) <> (registration_order_id IS NOT NULL)),
    CHECK ((status='REQUESTED')=(decided_by IS NULL)),
    CHECK ((decided_by IS NULL)=(decision_reason IS NULL) AND (decided_by IS NULL)=(decided_at IS NULL)),
    CHECK (decided_by IS NULL OR decided_by<>requested_by),
    CHECK (status<>'SUCCESS' OR (provider_refund_id IS NOT NULL AND provider_status='SUCCESS'))
);
CREATE UNIQUE INDEX commercial_refund_one_open ON commercial_refund_requests(gateway_order_id)
    WHERE status IN ('REQUESTED','SUBMITTING','UNCERTAIN','PENDING');
CREATE INDEX commercial_refund_request_order ON commercial_refund_requests(gateway_order_id,requested_at DESC);
CREATE FUNCTION commercial_refund_request_guard() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP='INSERT' THEN
        IF NEW.status<>'REQUESTED' OR NEW.merchant_refund_id<>'tmr'||replace(NEW.id::text,'-','')
            OR NOT (
              EXISTS(SELECT 1 FROM commercial_live_orders o WHERE o.id=NEW.live_order_id
                  AND o.status='VERIFIED' AND o.gateway_order_id=NEW.gateway_order_id
                  AND o.provider_payment_id=NEW.payment_id AND o.amount_minor>=NEW.amount_minor)
              OR EXISTS(SELECT 1 FROM commercial_registration_orders o WHERE o.id=NEW.registration_order_id
                  AND o.status IN ('PAID_AWAITING_APPROVAL','REVIEW') AND o.linked_order_id IS NULL
                  AND o.gateway_order_id=NEW.gateway_order_id AND o.provider_payment_id=NEW.payment_id
                  AND o.amount_minor>=NEW.amount_minor)
            ) THEN RAISE EXCEPTION 'Refund must reference an independently verified payment' USING ERRCODE='23514'; END IF;
    ELSE
        IF (to_jsonb(NEW)-ARRAY['decided_by','decision_reason','decided_at','status','provider_refund_id','provider_status','refund_arn','last_checked_at'])
           IS DISTINCT FROM
           (to_jsonb(OLD)-ARRAY['decided_by','decision_reason','decided_at','status','provider_refund_id','provider_status','refund_arn','last_checked_at'])
           OR (OLD.decided_by IS NOT NULL AND (NEW.decided_by,NEW.decision_reason,NEW.decided_at)
               IS DISTINCT FROM (OLD.decided_by,OLD.decision_reason,OLD.decided_at))
           OR (OLD.provider_refund_id IS NOT NULL AND NEW.provider_refund_id IS DISTINCT FROM OLD.provider_refund_id)
           OR (OLD.status IN ('SUCCESS','DECLINED','FAILED','CANCELLED','REJECTED') AND NEW IS DISTINCT FROM OLD)
           OR (OLD.status='REQUESTED' AND NEW.status NOT IN ('REQUESTED','DECLINED','SUBMITTING'))
           OR (OLD.status<>'REQUESTED' AND NEW.status IN ('REQUESTED','DECLINED')) THEN
            RAISE EXCEPTION 'Invalid or immutable refund transition' USING ERRCODE='23514';
        END IF;
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER commercial_refund_instruction_guard BEFORE INSERT OR UPDATE ON commercial_refund_requests
    FOR EACH ROW EXECUTE FUNCTION commercial_refund_request_guard();

-- Prevent a registration payment from being transferred to a plant while
-- a refund instruction is outstanding, or after a provider refund succeeded.
CREATE FUNCTION commercial_registration_refund_link_guard() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.status='LINKED' AND OLD.status<>'LINKED' AND EXISTS(
        SELECT 1 FROM commercial_refund_requests q WHERE q.gateway_order_id=NEW.gateway_order_id
        AND q.status NOT IN ('DECLINED','FAILED','CANCELLED','REJECTED')
    ) THEN RAISE EXCEPTION 'Registration refund requires resolution before linking' USING ERRCODE='23514'; END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER commercial_registration_refund_link BEFORE UPDATE ON commercial_registration_orders
    FOR EACH ROW EXECUTE FUNCTION commercial_registration_refund_link_guard();
