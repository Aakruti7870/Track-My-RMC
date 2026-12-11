-- Production commercial billing is separate from physical concrete payments
-- and sandbox checkout. All money is integer INR paise. This migration does
-- not enable charging, send messages, or change existing operational access.
CREATE TABLE commercial_live_orders (
    id UUID PRIMARY KEY,
    plant_id UUID NOT NULL REFERENCES rmc_plants(id) ON DELETE RESTRICT,
    payer_id UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    request_key TEXT NOT NULL,
    gateway_order_id TEXT NOT NULL UNIQUE,
    catalog_version BIGINT NOT NULL REFERENCES commercial_catalog_versions(version) ON DELETE RESTRICT,
    sku TEXT NOT NULL CHECK (sku IN ('ESSENTIAL_1M','PROFESSIONAL_3M','BUSINESS_6M','ENTERPRISE_12M','PROMOTION_7D','PROMOTION_15D','PROMOTION_30D')),
    amount_minor BIGINT NOT NULL CHECK (amount_minor BETWEEN 100 AND 100000000),
    seller_name TEXT NOT NULL CHECK (length(btrim(seller_name)) BETWEEN 2 AND 200),
    seller_address TEXT NOT NULL CHECK (length(btrim(seller_address)) BETWEEN 5 AND 500),
    tax_mode TEXT NOT NULL CHECK (tax_mode='UNREGISTERED_APPROVED'),
    billing_name TEXT NOT NULL,
    billing_address TEXT NOT NULL,
    billing_email TEXT NOT NULL,
    billing_phone TEXT NOT NULL,
    terms_version TEXT NOT NULL,
    terms_url TEXT NOT NULL,
    refund_url TEXT NOT NULL,
    accepted_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    status TEXT NOT NULL DEFAULT 'PENDING' CHECK (status IN ('PENDING','REVIEW','VERIFIED')),
    session_id TEXT,
    provider_payment_id TEXT UNIQUE,
    verified_at TIMESTAMPTZ,
    next_reconcile_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    UNIQUE(payer_id,request_key),
    CHECK ((status='VERIFIED')=(provider_payment_id IS NOT NULL AND verified_at IS NOT NULL))
);
CREATE UNIQUE INDEX commercial_live_pending_plant ON commercial_live_orders(plant_id)
    WHERE status IN ('PENDING','REVIEW');
CREATE INDEX commercial_live_reconcile_due ON commercial_live_orders(next_reconcile_at);
CREATE TABLE commercial_live_entitlements (
    order_id UUID PRIMARY KEY REFERENCES commercial_live_orders(id) ON DELETE RESTRICT,
    plant_id UUID NOT NULL REFERENCES rmc_plants(id) ON DELETE RESTRICT,
    payment_id UUID NOT NULL UNIQUE REFERENCES plant_plan_payments(id) ON DELETE RESTRICT,
    subscription_id UUID UNIQUE REFERENCES plant_plan_subscriptions(id) ON DELETE RESTRICT,
    promotion_id UUID REFERENCES plant_promotions(id) ON DELETE RESTRICT,
    starts_at TIMESTAMPTZ NOT NULL,
    ends_at TIMESTAMPTZ NOT NULL CHECK (ends_at>starts_at),
    sku TEXT NOT NULL,
    refund_review BOOLEAN NOT NULL DEFAULT FALSE,
    CHECK ((subscription_id IS NOT NULL) <> (promotion_id IS NOT NULL))
);
CREATE INDEX commercial_live_entitlements_plant ON commercial_live_entitlements(plant_id,ends_at);
CREATE TABLE commercial_invoice_sequences (
    fiscal_year INTEGER PRIMARY KEY,
    last_number BIGINT NOT NULL CHECK (last_number BETWEEN 1 AND 99999999)
);
CREATE TABLE commercial_live_invoices (
    order_id UUID PRIMARY KEY REFERENCES commercial_live_orders(id) ON DELETE RESTRICT,
    invoice_number TEXT NOT NULL UNIQUE,
    issued_at TIMESTAMPTZ NOT NULL,
    snapshot JSONB NOT NULL
);
CREATE TABLE commercial_live_refunds (
    provider_refund_id TEXT PRIMARY KEY,
    order_id UUID NOT NULL REFERENCES commercial_live_orders(id) ON DELETE RESTRICT,
    provider_payment_id TEXT NOT NULL,
    amount_minor BIGINT NOT NULL CHECK (amount_minor>0),
    status TEXT NOT NULL CHECK (status IN ('PENDING','SUCCESS','CANCELLED','ONHOLD','FAILED','REVIEW')),
    last_checked_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp()
);
CREATE INDEX commercial_live_refunds_order ON commercial_live_refunds(order_id);
CREATE TABLE commercial_live_outbox (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    event_key TEXT NOT NULL UNIQUE,
    plant_id UUID NOT NULL REFERENCES rmc_plants(id) ON DELETE RESTRICT,
    order_id UUID REFERENCES commercial_live_orders(id) ON DELETE RESTRICT,
    recipient_user UUID REFERENCES users(id) ON DELETE SET NULL,
    recipient TEXT NOT NULL,
    subject TEXT NOT NULL,
    body TEXT NOT NULL,
    reminder_end TIMESTAMPTZ,
    state TEXT NOT NULL DEFAULT 'PENDING' CHECK (state IN ('PENDING','SENDING','ACCEPTED','FAILED','UNCERTAIN','CANCELLED')),
    attempts INTEGER NOT NULL DEFAULT 0 CHECK (attempts>=0),
    first_attempt_at TIMESTAMPTZ,
    available_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    provider_id TEXT UNIQUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp()
);
CREATE INDEX commercial_live_outbox_due ON commercial_live_outbox(available_at) WHERE state IN ('PENDING','SENDING');

-- Existing assignments are preserved for plants not yet enrolled in paid
-- commercial subscriptions. After enrollment only a current, non-refund-
-- reviewed annual period can authorize cross-role access.
CREATE FUNCTION commercial_annual_allowed(target_plant UUID)
RETURNS BOOLEAN LANGUAGE sql STABLE AS $$
    SELECT NOT EXISTS(SELECT 1 FROM commercial_live_entitlements e
        WHERE e.plant_id=target_plant AND e.subscription_id IS NOT NULL)
    OR EXISTS(SELECT 1 FROM commercial_live_entitlements e
        JOIN plant_plan_subscriptions s ON s.id=e.subscription_id
        WHERE e.plant_id=target_plant AND e.sku='ENTERPRISE_12M'
          AND NOT e.refund_review AND s.status='ACTIVE'
          AND s.current_period_start<=statement_timestamp()
          AND s.current_period_end>statement_timestamp()
          AND e.starts_at<=statement_timestamp() AND e.ends_at>statement_timestamp());
$$;

-- Reservation is serialized across payers and uses the production cycle
-- history, not the isolated sandbox cycle.
CREATE FUNCTION commercial_live_reserve() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    idx INTEGER;
    expected BIGINT;
    days INTEGER;
    cycle BIGINT;
    used_count BIGINT;
BEGIN
    PERFORM id FROM rmc_plants WHERE id=NEW.plant_id AND is_active FOR UPDATE;
    IF NOT FOUND OR NOT EXISTS(SELECT 1 FROM users u JOIN rmc_plants p ON p.id=NEW.plant_id
        WHERE u.id=NEW.payer_id AND u.is_active AND u.work_email_verified_at IS NOT NULL
        AND ((p.owner_id=u.id AND u.role IN ('owner','plant_owner')) OR EXISTS(
            SELECT 1 FROM plant_staff ps WHERE ps.plant_id=p.id AND ps.user_id=u.id
              AND ps.role=u.role AND ps.role IN ('admin','dispatcher','supervisor','operator','quality_engineer','accountant','store_manager','fleet_manager')
              AND ps.is_active AND ps.removed_at IS NULL AND ps.employment_status='ACTIVE')))
        OR NOT EXISTS(SELECT 1 FROM plant_listing_requests
        WHERE plant_id=NEW.plant_id AND status='APPROVED') OR EXISTS(
        SELECT 1 FROM play_review_fixtures WHERE plant_id=NEW.plant_id OR user_id=NEW.payer_id) THEN
        RAISE EXCEPTION 'Approved commercial plant required' USING ERRCODE='23514';
    END IF;
    IF EXISTS(SELECT 1 FROM commercial_live_orders
        WHERE payer_id=NEW.payer_id AND request_key=NEW.request_key) THEN RETURN NEW; END IF;
    idx := CASE NEW.sku WHEN 'ESSENTIAL_1M' THEN 1 WHEN 'PROFESSIONAL_3M' THEN 2
        WHEN 'BUSINESS_6M' THEN 3 WHEN 'ENTERPRISE_12M' THEN 4
        WHEN 'PROMOTION_7D' THEN 5 WHEN 'PROMOTION_15D' THEN 6 WHEN 'PROMOTION_30D' THEN 7 END;
    SELECT prices[idx] INTO expected FROM commercial_catalog_versions WHERE version=NEW.catalog_version;
    IF expected IS DISTINCT FROM NEW.amount_minor OR NEW.status<>'PENDING' THEN
        RAISE EXCEPTION 'Order price mismatch' USING ERRCODE='23514';
    END IF;
    days := CASE NEW.sku WHEN 'PROMOTION_7D' THEN 7 WHEN 'PROMOTION_15D' THEN 15
        WHEN 'PROMOTION_30D' THEN 30 ELSE NULL END;
    IF days IS NOT NULL THEN
        SELECT COALESCE(MAX(cycle_number),1) INTO cycle FROM plant_promotion_cycle_purchases WHERE plant_id=NEW.plant_id;
        SELECT count(*) INTO used_count FROM plant_promotion_cycle_purchases WHERE plant_id=NEW.plant_id AND cycle_number=cycle;
        IF used_count<3 AND EXISTS(SELECT 1 FROM plant_promotion_cycle_purchases WHERE plant_id=NEW.plant_id
            AND cycle_number=cycle AND duration_days=days) THEN
            RAISE EXCEPTION 'Promotion duration already used' USING ERRCODE='23514';
        END IF;
        IF EXISTS(SELECT 1 FROM plant_promotions WHERE plant_id=NEW.plant_id
            AND (status IN ('PAUSED','REVOKED') OR (status='ACTIVE' AND ends_at IS NULL))) THEN
            RAISE EXCEPTION 'Promotion requires administrator review' USING ERRCODE='23514';
        END IF;
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER commercial_live_reserve_slot BEFORE INSERT ON commercial_live_orders
    FOR EACH ROW EXECUTE FUNCTION commercial_live_reserve();

CREATE FUNCTION commercial_live_order_immutable() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF (to_jsonb(NEW)-ARRAY['status','session_id','provider_payment_id','verified_at','next_reconcile_at'])
       IS DISTINCT FROM
       (to_jsonb(OLD)-ARRAY['status','session_id','provider_payment_id','verified_at','next_reconcile_at']) THEN
        RAISE EXCEPTION 'Commercial order identity is immutable' USING ERRCODE='23514';
    END IF;
    IF OLD.status='VERIFIED' AND (NEW.status IS DISTINCT FROM OLD.status OR
        NEW.provider_payment_id IS DISTINCT FROM OLD.provider_payment_id OR
        NEW.verified_at IS DISTINCT FROM OLD.verified_at) THEN
        RAISE EXCEPTION 'Verified payment identity is immutable' USING ERRCODE='23514';
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER commercial_live_order_guard BEFORE UPDATE ON commercial_live_orders
    FOR EACH ROW EXECUTE FUNCTION commercial_live_order_immutable();

-- Called only after independently verifying Cashfree order/payment identity,
-- currency and exact amount. Locks serialize fulfillment, renewal and cycle
-- consumption. Invoice, receipt outbox and entitlement commit together.
CREATE FUNCTION commercial_live_post_verified(target_order UUID, payment_ref TEXT)
RETURNS UUID LANGUAGE plpgsql AS $$
DECLARE
    o commercial_live_orders%ROWTYPE;
    plant UUID;
    payment UUID;
    sub UUID;
    promo UUID;
    plan UUID;
    days INTEGER;
    months INTEGER;
    starts TIMESTAMPTZ;
    ends TIMESTAMPTZ;
    paid TIMESTAMPTZ := clock_timestamp();
    fiscal INTEGER;
    seq BIGINT;
    invoice TEXT;
    snapshot JSONB;
BEGIN
    SELECT plant_id INTO plant FROM commercial_live_orders WHERE id=target_order;
    PERFORM id FROM rmc_plants WHERE id=plant AND is_active FOR UPDATE;
    IF NOT FOUND THEN RAISE EXCEPTION 'Inactive commercial plant requires review' USING ERRCODE='23514'; END IF;
    SELECT * INTO STRICT o FROM commercial_live_orders WHERE id=target_order FOR UPDATE;
    IF o.status='VERIFIED' THEN
        IF o.provider_payment_id<>payment_ref THEN RAISE EXCEPTION 'Payment identity mismatch' USING ERRCODE='23514'; END IF;
        RETURN o.id;
    END IF;
    IF payment_ref IS NULL OR payment_ref !~ '^[0-9]{1,100}$' OR NOT EXISTS(
        SELECT 1 FROM plant_listing_requests WHERE plant_id=plant AND status='APPROVED') THEN
        RAISE EXCEPTION 'Invalid verified payment or plant approval' USING ERRCODE='23514';
    END IF;
    days := CASE o.sku WHEN 'PROMOTION_7D' THEN 7 WHEN 'PROMOTION_15D' THEN 15 WHEN 'PROMOTION_30D' THEN 30 END;
    months := CASE o.sku WHEN 'ESSENTIAL_1M' THEN 1 WHEN 'PROFESSIONAL_3M' THEN 3
        WHEN 'BUSINESS_6M' THEN 6 WHEN 'ENTERPRISE_12M' THEN 12 END;
    INSERT INTO plant_plan_payments(plant_id,order_number,amount,gateway_order_id,payment_status,paid_at)
        VALUES(plant,o.gateway_order_id,o.amount_minor::numeric/100,o.gateway_order_id,'PAID',paid)
        RETURNING id INTO payment;
    IF days IS NULL THEN
        SELECT GREATEST(paid,COALESCE(MAX(current_period_end),paid)) INTO starts
          FROM plant_plan_subscriptions WHERE plant_id=plant AND status='ACTIVE';
        ends := ((starts AT TIME ZONE 'Asia/Kolkata') + make_interval(months => months)) AT TIME ZONE 'Asia/Kolkata';
        INSERT INTO plant_subscription_plans(plan_code,name,monthly_price,features,is_active)
        VALUES(o.sku,CASE o.sku WHEN 'ESSENTIAL_1M' THEN 'Essential Monthly'
            WHEN 'PROFESSIONAL_3M' THEN 'Professional Quarterly'
            WHEN 'BUSINESS_6M' THEN 'Business Plus' ELSE 'Enterprise 360 Annual' END,
            round(o.amount_minor::numeric/(100*months),2),'[]'::jsonb,TRUE)
        ON CONFLICT(plan_code) DO NOTHING;
        SELECT id INTO STRICT plan FROM plant_subscription_plans WHERE plan_code=o.sku;
        INSERT INTO plant_plan_subscriptions(plant_id,plan_id,status,current_period_start,current_period_end)
        VALUES(plant,plan,'ACTIVE',starts,ends) RETURNING id INTO sub;
    ELSE
        PERFORM record_verified_plant_promotion_cycle(plant,days,payment);
        SELECT GREATEST(paid,COALESCE(ends_at,paid)) INTO starts FROM plant_promotions
            WHERE plant_id=plant AND status NOT IN ('PAUSED','REVOKED') AND
            NOT (status='ACTIVE' AND ends_at IS NULL) FOR UPDATE;
        IF NOT FOUND THEN
            IF EXISTS(SELECT 1 FROM plant_promotions WHERE plant_id=plant) THEN
                RAISE EXCEPTION 'Promotion requires review' USING ERRCODE='23514';
            END IF;
            starts := paid;
        END IF;
        ends := starts + make_interval(days => days);
        INSERT INTO plant_promotions(plant_id,radius_km,status,starts_at,ends_at,audit_reason)
        VALUES(plant,30,'ACTIVE',paid,ends,'Verified commercial payment')
        ON CONFLICT(plant_id) DO UPDATE SET ends_at=EXCLUDED.ends_at,status='ACTIVE',
            starts_at=CASE WHEN plant_promotions.status='ACTIVE' AND plant_promotions.ends_at>paid
                THEN plant_promotions.starts_at ELSE paid END,
            audit_reason='Verified commercial payment',updated_at=paid
        RETURNING id INTO promo;
    END IF;
    INSERT INTO commercial_live_entitlements(order_id,plant_id,payment_id,subscription_id,promotion_id,starts_at,ends_at,sku)
        VALUES(o.id,plant,payment,sub,promo,starts,ends,o.sku);
    UPDATE commercial_live_orders SET status='VERIFIED',provider_payment_id=payment_ref,verified_at=paid,
        next_reconcile_at=paid+INTERVAL '1 hour' WHERE id=o.id;
    fiscal := EXTRACT(YEAR FROM (paid AT TIME ZONE 'Asia/Kolkata') - INTERVAL '3 months')::integer;
    INSERT INTO commercial_invoice_sequences(fiscal_year,last_number) VALUES(fiscal,1)
    ON CONFLICT(fiscal_year) DO UPDATE SET last_number=commercial_invoice_sequences.last_number+1
    RETURNING last_number INTO seq;
    invoice := 'TMR-'||right(fiscal::text,2)||'-'||lpad(seq::text,8,'0');
    snapshot := jsonb_build_object('document_type','COMMERCIAL_INVOICE','invoice_number',invoice,
        'issued_at',paid,'seller_name',o.seller_name,'seller_address',o.seller_address,
        'buyer_name',o.billing_name,'buyer_address',o.billing_address,'buyer_email',o.billing_email,
        'sku',o.sku,'currency','INR','subtotal_minor',o.amount_minor,'gst_minor',0,'total_minor',o.amount_minor,
        'tax_mode',o.tax_mode,'payment_id',payment_ref,'gateway_order_id',o.gateway_order_id,
        'starts_at',starts,'ends_at',ends,'catalog_version',o.catalog_version,'terms_version',o.terms_version);
    INSERT INTO commercial_live_invoices(order_id,invoice_number,issued_at,snapshot)
        VALUES(o.id,invoice,paid,snapshot);
    INSERT INTO commercial_live_outbox(event_key,plant_id,order_id,recipient_user,recipient,subject,body)
    VALUES('invoice/'||o.id,plant,o.id,o.payer_id,o.billing_email,
        'TrackMyRMC payment confirmed - '||invoice,
        'Payment verified. Commercial invoice '||invoice||E'\nSeller: '||o.seller_name||E'\n'||o.seller_address||
        E'\nBuyer: '||o.billing_name||E'\n'||o.billing_address||E'\nPackage: '||o.sku||
        E'\nPaid INR: '||to_char(o.amount_minor::numeric/100,'FM999999990.00')||E'\nGST not collected. Not a GST tax invoice.'||
        E'\nPayment reference: '||payment_ref||E'\nService period: '||(starts AT TIME ZONE 'Asia/Kolkata')::text||
        ' IST to '||(ends AT TIME ZONE 'Asia/Kolkata')::text||E' IST\nSupport: +91 74982 86760 / support@trackmyrmc.com');
    INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
        VALUES(o.payer_id,'commercial.payment.verified','commercial_order',o.id::text,
        jsonb_build_object('plant_id',plant,'invoice',invoice,'amount_minor',o.amount_minor,'sku',o.sku));
    RETURN o.id;
END;
$$;

CREATE FUNCTION commercial_live_invoice_immutable() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'Issued commercial invoices cannot be changed' USING ERRCODE='23514';
END;
$$;
CREATE TRIGGER commercial_live_invoice_guard BEFORE UPDATE OR DELETE ON commercial_live_invoices
    FOR EACH ROW EXECUTE FUNCTION commercial_live_invoice_immutable();
