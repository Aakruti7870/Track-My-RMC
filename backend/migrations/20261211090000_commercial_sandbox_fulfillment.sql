-- Exercise the full commercial fulfillment lifecycle with Cashfree TEST
-- payments only. These tables are deliberately not used by operational access,
-- public plant discovery, real payment history or production invoice systems.
CREATE TABLE commercial_sandbox_entitlements (
    order_id UUID PRIMARY KEY REFERENCES commercial_cashfree_sandbox_orders(id) ON DELETE RESTRICT,
    plant_id UUID NOT NULL REFERENCES rmc_plants(id) ON DELETE RESTRICT,
    sku TEXT NOT NULL,
    starts_at TIMESTAMPTZ NOT NULL,
    ends_at TIMESTAMPTZ NOT NULL CHECK (ends_at > starts_at),
    cycle_number BIGINT,
    promotion_days INTEGER,
    multi_role_accounts INTEGER NOT NULL DEFAULT 0 CHECK (multi_role_accounts IN (0,3)),
    CHECK ((cycle_number IS NULL AND promotion_days IS NULL) OR
        (cycle_number > 0 AND promotion_days IN (7,15,30) AND multi_role_accounts = 0)),
    UNIQUE(plant_id,cycle_number,promotion_days)
);
CREATE INDEX commercial_sandbox_entitlements_plant_period
    ON commercial_sandbox_entitlements(plant_id,ends_at);

CREATE FUNCTION commercial_sandbox_cycle(target_plant UUID)
RETURNS JSONB LANGUAGE sql STABLE AS $$
    WITH latest AS (
        SELECT cycle_number, COUNT(*) AS used_count,
               jsonb_agg(promotion_days ORDER BY promotion_days) AS used
        FROM commercial_sandbox_entitlements
        WHERE plant_id=target_plant AND cycle_number IS NOT NULL
        GROUP BY cycle_number ORDER BY cycle_number DESC LIMIT 1
    ), current_cycle AS (
        SELECT COALESCE((SELECT cycle_number + CASE WHEN used_count=3 THEN 1 ELSE 0 END FROM latest),1) AS number,
               COALESCE((SELECT CASE WHEN used_count=3 THEN '[]'::jsonb ELSE used END FROM latest),'[]'::jsonb) AS used
    )
    SELECT jsonb_build_object(
        'cycle_number',number,
        'used_days',used,
        'available_days',to_jsonb(ARRAY(SELECT d FROM unnest(ARRAY[7,15,30]) AS x(d)
            WHERE NOT (used @> jsonb_build_array(d)) ORDER BY d))
    ) FROM current_cycle;
$$;

-- All purchase writers lock the plant first. The existing one-pending-order
-- index reserves the entire plant while the gateway outcome is unresolved.
CREATE FUNCTION commercial_sandbox_reserve() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    days INTEGER;
BEGIN
    PERFORM id FROM rmc_plants WHERE id=NEW.plant_id AND is_active FOR UPDATE;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'Test plant is not active' USING ERRCODE='23514';
    END IF;
    -- A retry of an existing request must reach the unique request-key check;
    -- it cannot create or consume a new slot even after a cycle rolls over.
    IF EXISTS(SELECT 1 FROM commercial_cashfree_sandbox_orders
        WHERE payer_id=NEW.payer_id AND request_key=NEW.request_key) THEN
        RETURN NEW;
    END IF;
    days := CASE NEW.sku WHEN 'PROMOTION_7D' THEN 7 WHEN 'PROMOTION_15D' THEN 15
        WHEN 'PROMOTION_30D' THEN 30 ELSE NULL END;
    IF days IS NOT NULL AND NOT (commercial_sandbox_cycle(NEW.plant_id)->'available_days'
        @> jsonb_build_array(days)) THEN
        RAISE EXCEPTION 'Promotion already used in this test cycle' USING ERRCODE='23514';
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER commercial_sandbox_reserve_slot BEFORE INSERT
    ON commercial_cashfree_sandbox_orders FOR EACH ROW
    EXECUTE FUNCTION commercial_sandbox_reserve();

-- Only the verified transition from provider reconciliation fulfills a test
-- package. The order, immutable package identity, test period and receipt are
-- committed together. An order replay is a no-op.
CREATE FUNCTION commercial_sandbox_fulfill() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    days INTEGER;
    months INTEGER;
    cycle BIGINT;
    period_start TIMESTAMPTZ;
    period_end TIMESTAMPTZ;
BEGIN
    IF OLD.plant_id IS DISTINCT FROM NEW.plant_id OR OLD.payer_id IS DISTINCT FROM NEW.payer_id
        OR OLD.sku IS DISTINCT FROM NEW.sku OR OLD.amount_minor IS DISTINCT FROM NEW.amount_minor
        OR OLD.gateway_order_id IS DISTINCT FROM NEW.gateway_order_id
        OR OLD.request_key IS DISTINCT FROM NEW.request_key
        OR OLD.terms_version IS DISTINCT FROM NEW.terms_version
        OR OLD.accepted_at IS DISTINCT FROM NEW.accepted_at
        OR OLD.business_name IS DISTINCT FROM NEW.business_name
        OR OLD.billing_email IS DISTINCT FROM NEW.billing_email THEN
        RAISE EXCEPTION 'Test order identity is immutable' USING ERRCODE='23514';
    END IF;
    IF OLD.status='VERIFIED' THEN
        IF NEW.status IS DISTINCT FROM OLD.status OR NEW.provider_payment_id IS DISTINCT FROM OLD.provider_payment_id
            OR NEW.verified_at IS DISTINCT FROM OLD.verified_at THEN
            RAISE EXCEPTION 'Verified test payment is immutable' USING ERRCODE='23514';
        END IF;
        RETURN NEW;
    END IF;
    IF NEW.status <> 'VERIFIED' THEN RETURN NEW; END IF;
    IF OLD.status NOT IN ('PENDING','REVIEW') THEN
        RAISE EXCEPTION 'Invalid verified transition' USING ERRCODE='23514';
    END IF;
    -- Reconciliation takes the plant lock before the order lock.
    days := CASE NEW.sku WHEN 'PROMOTION_7D' THEN 7 WHEN 'PROMOTION_15D' THEN 15
        WHEN 'PROMOTION_30D' THEN 30 ELSE NULL END;
    months := CASE NEW.sku WHEN 'ESSENTIAL_1M' THEN 1 WHEN 'PROFESSIONAL_3M' THEN 3
        WHEN 'BUSINESS_6M' THEN 6 WHEN 'ENTERPRISE_12M' THEN 12 ELSE NULL END;
    SELECT GREATEST(NEW.verified_at,COALESCE(MAX(ends_at),NEW.verified_at))
        INTO period_start FROM commercial_sandbox_entitlements
        WHERE plant_id=NEW.plant_id AND (promotion_days IS NULL)=(days IS NULL);
    IF days IS NOT NULL THEN
        cycle := (commercial_sandbox_cycle(NEW.plant_id)->>'cycle_number')::bigint;
        period_end := period_start + make_interval(days => days);
    ELSE
        -- Use Indian calendar months rather than 30-day approximations.
        period_end := ((period_start AT TIME ZONE 'Asia/Kolkata') + make_interval(months => months))
            AT TIME ZONE 'Asia/Kolkata';
    END IF;
    INSERT INTO commercial_sandbox_entitlements(order_id,plant_id,sku,starts_at,ends_at,
        cycle_number,promotion_days,multi_role_accounts)
    VALUES(NEW.id,NEW.plant_id,NEW.sku,period_start,period_end,cycle,days,
        CASE WHEN NEW.sku='ENTERPRISE_12M' THEN 3 ELSE 0 END);
    RETURN NEW;
END;
$$;
CREATE TRIGGER commercial_sandbox_fulfill_verified AFTER UPDATE
    ON commercial_cashfree_sandbox_orders FOR EACH ROW
    EXECUTE FUNCTION commercial_sandbox_fulfill();

-- No preexisting test receipts are retroactively treated as purchased packages.
-- Historical staging data remains available; only new verified transitions
-- exercise the test entitlement ledger.
