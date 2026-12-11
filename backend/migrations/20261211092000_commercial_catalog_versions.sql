-- Immutable versioned commercial pricing. Version 1 is the agreed launch
-- display catalog. It does not authorize real checkout or tax collection.
CREATE TABLE commercial_catalog_versions (
    version BIGINT PRIMARY KEY CHECK (version > 0),
    prices BIGINT[] NOT NULL CHECK (
        cardinality(prices)=7 AND array_ndims(prices)=1 AND array_lower(prices,1)=1 AND array_length(prices,1)=7
        AND array_position(prices,NULL::bigint) IS NULL
        AND prices[1] BETWEEN 100 AND 100000000
        AND prices[2] BETWEEN prices[1] AND LEAST(prices[1]*3,100000000)
        AND prices[3] BETWEEN prices[2] AND LEAST(prices[1]*6,100000000)
        AND prices[4] BETWEEN prices[3] AND LEAST(prices[1]*12,100000000)
        AND prices[5] BETWEEN 100 AND 100000000
        AND prices[6] BETWEEN prices[5] AND 100000000
        AND prices[7] BETWEEN prices[6] AND 100000000
    ),
    created_by UUID REFERENCES users(id) ON DELETE RESTRICT,
    reason TEXT NOT NULL CHECK (length(btrim(reason)) BETWEEN 10 AND 500),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp()
);
INSERT INTO commercial_catalog_versions(version,prices,reason)
VALUES(1,ARRAY[999900,2599900,4499900,7999900,49900,89900,149900]::bigint[],
    'Agreed launch display prices; commercial collection disabled');

CREATE FUNCTION reject_commercial_catalog_change() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'Published commercial catalog versions are immutable' USING ERRCODE='23514';
END;
$$;
CREATE TRIGGER commercial_catalog_immutable BEFORE UPDATE OR DELETE ON commercial_catalog_versions
    FOR EACH ROW EXECUTE FUNCTION reject_commercial_catalog_change();

ALTER TABLE commercial_cashfree_sandbox_orders ADD COLUMN catalog_version BIGINT NOT NULL
    DEFAULT 1 REFERENCES commercial_catalog_versions(version) ON DELETE RESTRICT;

CREATE FUNCTION validate_commercial_test_price() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    expected BIGINT;
    idx INTEGER;
BEGIN
    IF TG_OP='UPDATE' THEN
        IF NEW.catalog_version IS DISTINCT FROM OLD.catalog_version THEN
            RAISE EXCEPTION 'Order catalog version is immutable' USING ERRCODE='23514';
        END IF;
        RETURN NEW;
    END IF;
    idx := CASE NEW.sku WHEN 'ESSENTIAL_1M' THEN 1 WHEN 'PROFESSIONAL_3M' THEN 2
        WHEN 'BUSINESS_6M' THEN 3 WHEN 'ENTERPRISE_12M' THEN 4
        WHEN 'PROMOTION_7D' THEN 5 WHEN 'PROMOTION_15D' THEN 6 WHEN 'PROMOTION_30D' THEN 7 END;
    SELECT prices[idx] INTO expected FROM commercial_catalog_versions WHERE version=NEW.catalog_version;
    IF expected IS NULL OR NEW.amount_minor IS DISTINCT FROM expected OR NEW.status<>'PENDING' THEN
        RAISE EXCEPTION 'Test order does not match immutable catalog price' USING ERRCODE='23514';
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER commercial_test_price_guard BEFORE INSERT OR UPDATE ON commercial_cashfree_sandbox_orders
    FOR EACH ROW EXECUTE FUNCTION validate_commercial_test_price();
