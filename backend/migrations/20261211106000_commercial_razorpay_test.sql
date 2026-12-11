-- Razorpay TEST orders are isolated from every live payment, entitlement,
-- invoice, promotion cycle and Cashfree refund table.
CREATE TABLE commercial_razorpay_test_orders (
    id UUID PRIMARY KEY,
    plant_id UUID NOT NULL REFERENCES rmc_plants(id) ON DELETE RESTRICT,
    payer_id UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    request_key UUID NOT NULL,
    catalog_version BIGINT NOT NULL REFERENCES commercial_catalog_versions(version) ON DELETE RESTRICT,
    sku TEXT NOT NULL CHECK (sku IN ('ESSENTIAL_1M','PROFESSIONAL_3M','BUSINESS_6M','ENTERPRISE_12M','PROMOTION_7D','PROMOTION_15D','PROMOTION_30D')),
    amount_minor BIGINT NOT NULL CHECK (amount_minor BETWEEN 100 AND 100000000),
    receipt TEXT NOT NULL UNIQUE CHECK (receipt='rzpt_'||replace(id::text,'-','')),
    provider_order_id TEXT UNIQUE CHECK (provider_order_id ~ '^order_[A-Za-z0-9]{1,80}$'),
    provider_payment_id TEXT UNIQUE CHECK (provider_payment_id ~ '^pay_[A-Za-z0-9]{1,80}$'),
    status TEXT NOT NULL DEFAULT 'CREATING' CHECK (status IN ('CREATING','PENDING','VERIFIED')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    verified_at TIMESTAMPTZ,
    UNIQUE(payer_id,request_key),
    CHECK ((status='CREATING')=(provider_order_id IS NULL)),
    CHECK ((status='VERIFIED')=(provider_payment_id IS NOT NULL AND verified_at IS NOT NULL))
);
CREATE UNIQUE INDEX commercial_razorpay_test_open_plant
    ON commercial_razorpay_test_orders(plant_id) WHERE status IN ('CREATING','PENDING');
CREATE FUNCTION commercial_razorpay_test_guard() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP='INSERT' THEN
        IF NEW.status<>'CREATING' OR NOT EXISTS(
            SELECT 1 FROM rmc_plants p JOIN users u ON u.id=p.owner_id
            WHERE p.id=NEW.plant_id AND p.is_active AND u.id=NEW.payer_id AND u.is_active
                AND u.role IN ('owner','plant_owner') AND u.work_email_verified_at IS NOT NULL
                AND NOT EXISTS(SELECT 1 FROM play_review_fixtures f WHERE f.plant_id=p.id OR f.user_id=u.id)
        ) OR NEW.amount_minor IS DISTINCT FROM (
            SELECT prices[CASE NEW.sku WHEN 'ESSENTIAL_1M' THEN 1 WHEN 'PROFESSIONAL_3M' THEN 2
                WHEN 'BUSINESS_6M' THEN 3 WHEN 'ENTERPRISE_12M' THEN 4 WHEN 'PROMOTION_7D' THEN 5
                WHEN 'PROMOTION_15D' THEN 6 WHEN 'PROMOTION_30D' THEN 7 END]
            FROM commercial_catalog_versions WHERE version=NEW.catalog_version
        ) THEN RAISE EXCEPTION 'Invalid test order identity or quote' USING ERRCODE='23514'; END IF;
    ELSE
        IF (to_jsonb(NEW)-ARRAY['provider_order_id','provider_payment_id','status','verified_at'])
            IS DISTINCT FROM (to_jsonb(OLD)-ARRAY['provider_order_id','provider_payment_id','status','verified_at'])
            OR (OLD.provider_order_id IS NOT NULL AND NEW.provider_order_id IS DISTINCT FROM OLD.provider_order_id)
            OR (OLD.status='VERIFIED' AND NEW IS DISTINCT FROM OLD)
            OR (OLD.status='PENDING' AND NEW.status='CREATING') THEN
            RAISE EXCEPTION 'Immutable Razorpay test order' USING ERRCODE='23514';
        END IF;
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER commercial_razorpay_test_identity BEFORE INSERT OR UPDATE ON commercial_razorpay_test_orders
    FOR EACH ROW EXECUTE FUNCTION commercial_razorpay_test_guard();
