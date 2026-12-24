-- Local, tenant-scoped credential cleanup. No provider API calls or production WhatsApp changes.
ALTER TABLE meta_connect_pilots DROP CONSTRAINT meta_connect_pilots_status_check;
ALTER TABLE meta_connect_pilots ADD CONSTRAINT meta_connect_pilots_status_check
    CHECK (status IN ('REQUESTED','APPROVED','CONNECTED','SUSPENDED','WITHDRAWN','REAUTH_REQUIRED'));

-- Automated transitions must not impersonate a user in audit_logs.
CREATE TABLE meta_connect_lifecycle_events (
    plant_id UUID NOT NULL REFERENCES rmc_plants(id) ON DELETE CASCADE,
    revision INTEGER NOT NULL CHECK (revision > 0),
    reason TEXT NOT NULL CHECK (reason IN ('plant_ownership_or_activity_changed','grant_expired')),
    occurred_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (plant_id, revision)
);

-- Invalidate any prior consent, pending state, and credential in the same
-- transaction as a plant ownership transfer or deactivation.
CREATE FUNCTION meta_connect_invalidate_on_plant_change() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    WITH changed AS (
        UPDATE meta_connect_pilots
        SET status='WITHDRAWN', revision=revision+1, updated_at=clock_timestamp(),
            state_digest=NULL, state_expires_at=NULL, waba_id=NULL, phone_number_id=NULL,
            token_ciphertext=NULL, token_expires_at=NULL
        WHERE plant_id=NEW.id AND status<>'WITHDRAWN'
        RETURNING plant_id, revision
    )
    INSERT INTO meta_connect_lifecycle_events(plant_id,revision,reason)
    SELECT plant_id,revision,'plant_ownership_or_activity_changed' FROM changed;
    RETURN NEW;
END;
$$;

CREATE TRIGGER meta_connect_invalidate_plant_change
AFTER UPDATE OF owner_id,is_active ON rmc_plants
FOR EACH ROW
WHEN (OLD.owner_id IS DISTINCT FROM NEW.owner_id OR
      (OLD.is_active IS TRUE AND NEW.is_active IS NOT TRUE))
EXECUTE FUNCTION meta_connect_invalidate_on_plant_change();

-- Also remove stale local grants that may predate installation of this trigger.
WITH changed AS (
    UPDATE meta_connect_pilots c
    SET status='WITHDRAWN', revision=c.revision+1, updated_at=clock_timestamp(),
        state_digest=NULL, state_expires_at=NULL, waba_id=NULL, phone_number_id=NULL,
        token_ciphertext=NULL, token_expires_at=NULL
    FROM rmc_plants p
    WHERE c.plant_id=p.id AND c.status<>'WITHDRAWN'
      AND (c.owner_id IS DISTINCT FROM p.owner_id OR p.is_active IS NOT TRUE)
    RETURNING c.plant_id,c.revision
)
INSERT INTO meta_connect_lifecycle_events(plant_id,revision,reason)
SELECT plant_id,revision,'plant_ownership_or_activity_changed' FROM changed;

-- Called under the plant row lock during a new owner request. It cannot
-- remove an unexpired grant; no background activation is implied.
CREATE FUNCTION meta_connect_expire_for_plant(target_plant UUID) RETURNS void LANGUAGE sql AS $$
    WITH changed AS (
        UPDATE meta_connect_pilots
        SET status='REAUTH_REQUIRED', revision=revision+1, updated_at=clock_timestamp(),
            state_digest=NULL, state_expires_at=NULL, waba_id=NULL, phone_number_id=NULL,
            token_ciphertext=NULL, token_expires_at=NULL
        WHERE plant_id=target_plant AND status='CONNECTED'
          AND token_expires_at<=clock_timestamp()
        RETURNING plant_id,revision
    )
    INSERT INTO meta_connect_lifecycle_events(plant_id,revision,reason)
    SELECT plant_id,revision,'grant_expired' FROM changed;
$$;

-- Sweep only already expired credentials when this migration first runs.
WITH changed AS (
    UPDATE meta_connect_pilots
    SET status='REAUTH_REQUIRED', revision=revision+1, updated_at=clock_timestamp(),
        state_digest=NULL, state_expires_at=NULL, waba_id=NULL, phone_number_id=NULL,
        token_ciphertext=NULL, token_expires_at=NULL
    WHERE status='CONNECTED' AND token_expires_at<=clock_timestamp()
    RETURNING plant_id,revision
)
INSERT INTO meta_connect_lifecycle_events(plant_id,revision,reason)
SELECT plant_id,revision,'grant_expired' FROM changed;
