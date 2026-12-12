-- An OTP-proven contact lead is not a plant or an authenticated account.
-- Keep its first payment separate until explicit, audited plant approval.
CREATE TABLE commercial_registration_orders (
    id UUID PRIMARY KEY,
    registration_id UUID NOT NULL UNIQUE REFERENCES plant_owner_registration_requests(id) ON DELETE RESTRICT,
    gateway_order_id TEXT NOT NULL UNIQUE,
    catalog_version BIGINT NOT NULL REFERENCES commercial_catalog_versions(version) ON DELETE RESTRICT,
    sku TEXT NOT NULL CHECK (sku IN ('ESSENTIAL_1M','PROFESSIONAL_3M','BUSINESS_6M','ENTERPRISE_12M')),
    amount_minor BIGINT NOT NULL CHECK (amount_minor BETWEEN 100 AND 100000000),
    seller_name TEXT NOT NULL,
    seller_address TEXT NOT NULL,
    billing_name TEXT NOT NULL,
    billing_address TEXT NOT NULL,
    billing_email TEXT NOT NULL,
    billing_phone TEXT NOT NULL,
    terms_version TEXT NOT NULL,
    terms_url TEXT NOT NULL,
    refund_url TEXT NOT NULL,
    accepted_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    status TEXT NOT NULL DEFAULT 'PENDING' CHECK (status IN ('PENDING','PAID_AWAITING_APPROVAL','REVIEW','LINKED')),
    session_id TEXT,
    provider_payment_id TEXT UNIQUE,
    verified_at TIMESTAMPTZ,
    next_reconcile_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    linked_order_id UUID UNIQUE REFERENCES commercial_live_orders(id) ON DELETE RESTRICT,
    CHECK ((provider_payment_id IS NULL)=(verified_at IS NULL)),
    CHECK (status NOT IN ('PAID_AWAITING_APPROVAL','LINKED') OR provider_payment_id IS NOT NULL),
    CHECK ((status='LINKED')=(linked_order_id IS NOT NULL))
);
CREATE INDEX commercial_registration_due ON commercial_registration_orders(next_reconcile_at) WHERE status<>'LINKED';

CREATE FUNCTION commercial_registration_order_guard() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE expected BIGINT;
BEGIN
    IF TG_OP='INSERT' THEN
        SELECT prices[CASE NEW.sku WHEN 'ESSENTIAL_1M' THEN 1 WHEN 'PROFESSIONAL_3M' THEN 2
            WHEN 'BUSINESS_6M' THEN 3 WHEN 'ENTERPRISE_12M' THEN 4 END]
            INTO expected FROM commercial_catalog_versions WHERE version=NEW.catalog_version;
        IF expected IS DISTINCT FROM NEW.amount_minor OR NEW.status<>'PENDING'
            OR NEW.gateway_order_id<>'trmc_reg_'||replace(NEW.id::text,'-','')
            OR NOT EXISTS(SELECT 1 FROM plant_owner_registration_requests r
                JOIN commercial_onboarding_sessions s ON s.registration_id=r.id
                WHERE r.id=NEW.registration_id AND r.email=NEW.billing_email
                AND r.whatsapp_number=NEW.billing_phone AND r.business_name=NEW.billing_name
                AND r.business_address=NEW.billing_address AND r.status IN ('PENDING','CONTACTED')
                AND s.email=r.email AND s.expires_at>clock_timestamp()) THEN
            RAISE EXCEPTION 'Invalid registration payment reservation' USING ERRCODE='23514';
        END IF;
    ELSE
        IF (to_jsonb(NEW)-ARRAY['status','session_id','provider_payment_id','verified_at','next_reconcile_at','linked_order_id'])
           IS DISTINCT FROM
           (to_jsonb(OLD)-ARRAY['status','session_id','provider_payment_id','verified_at','next_reconcile_at','linked_order_id'])
           OR (OLD.provider_payment_id IS NOT NULL AND
               (NEW.provider_payment_id IS DISTINCT FROM OLD.provider_payment_id OR NEW.verified_at IS DISTINCT FROM OLD.verified_at))
           OR (OLD.status='LINKED' AND NEW IS DISTINCT FROM OLD) THEN
            RAISE EXCEPTION 'Immutable registration payment evidence' USING ERRCODE='23514';
        END IF;
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER commercial_registration_guard BEFORE INSERT OR UPDATE ON commercial_registration_orders
    FOR EACH ROW EXECUTE FUNCTION commercial_registration_order_guard();

-- Extend the existing durable, idempotent commercial email delivery queue.
-- Registration acknowledgement does not pretend to be an invoice or plant.
ALTER TABLE commercial_live_outbox ALTER COLUMN plant_id DROP NOT NULL;
ALTER TABLE commercial_live_outbox ADD COLUMN registration_id UUID REFERENCES plant_owner_registration_requests(id) ON DELETE RESTRICT;
ALTER TABLE commercial_live_outbox ADD CONSTRAINT commercial_outbox_scope
    CHECK ((plant_id IS NOT NULL AND registration_id IS NULL)
        OR (plant_id IS NULL AND registration_id IS NOT NULL AND order_id IS NULL
            AND recipient_user IS NULL AND reminder_end IS NULL));
