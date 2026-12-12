-- Categories are available for setup enquiries. Approval only authorizes commissioning.
CREATE TABLE integration_categories (
    category text PRIMARY KEY CHECK (category ~ '^[a-z][a-z0-9_]{0,47}$'),
    display_name text NOT NULL,
    position smallint NOT NULL,
    requestable boolean NOT NULL DEFAULT false
);
INSERT INTO integration_categories VALUES
    ('batch', 'PLC & Batching Plant', 1, true),
    ('weighbridge', 'Digital Weighbridge', 2, true),
    ('accounting', 'TallyPrime', 3, true);

CREATE TABLE plant_integration_requests (
    plant_id uuid NOT NULL REFERENCES rmc_plants(id),
    category text NOT NULL REFERENCES integration_categories(category),
    owner_id uuid NOT NULL REFERENCES users(id),
    status text NOT NULL CHECK (status IN ('REQUESTED','APPROVED','SUSPENDED')),
    revision integer NOT NULL DEFAULT 1 CHECK (revision > 0),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (plant_id, category)
);

-- Keep the request and its history atomic. Ownership changes invalidate old approvals.
CREATE FUNCTION invalidate_industrial_requests_on_transfer() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    WITH suspended AS (
        UPDATE plant_integration_requests SET status='SUSPENDED',
            revision=revision+1, updated_at=clock_timestamp()
        WHERE plant_id=NEW.id AND status <> 'SUSPENDED' RETURNING category, revision
    )
    INSERT INTO audit_logs(action,resource_type,resource_id,metadata)
        SELECT 'integration.suspend','industrial_integration',NEW.id::text,
               jsonb_build_object('category',category,'revision',revision,'reason','Plant ownership or active status changed')
        FROM suspended;
    RETURN NEW;
END;
$$;
CREATE TRIGGER invalidate_industrial_requests
    AFTER UPDATE OF owner_id, is_active ON rmc_plants FOR EACH ROW
    WHEN (OLD.owner_id IS DISTINCT FROM NEW.owner_id OR (OLD.is_active AND NOT NEW.is_active))
    EXECUTE FUNCTION invalidate_industrial_requests_on_transfer();
