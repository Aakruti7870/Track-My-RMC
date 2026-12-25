-- Local Connect-only cleanup on owner deactivation; no provider calls.
ALTER TABLE meta_connect_lifecycle_events
    DROP CONSTRAINT meta_connect_lifecycle_events_reason_check;
ALTER TABLE meta_connect_lifecycle_events
    ADD CONSTRAINT meta_connect_lifecycle_events_reason_check
    CHECK (reason IN ('plant_ownership_or_activity_changed','grant_expired','owner_account_deactivated'));

CREATE INDEX meta_connect_pilots_active_owner_idx
    ON meta_connect_pilots(owner_id,plant_id) WHERE status<>'WITHDRAWN';

-- The UPDATE already locks the owner. Lock affected plants before modifying
-- pilot rows, in the same user -> plant -> pilot order as authorization.
-- The trigger changes only the separate Connect records.
CREATE FUNCTION meta_connect_invalidate_on_owner_deactivation() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM p.id
    FROM rmc_plants p JOIN meta_connect_pilots c ON c.plant_id=p.id
    WHERE c.owner_id=NEW.id AND c.status<>'WITHDRAWN'
    ORDER BY p.id FOR UPDATE OF p;

    WITH changed AS (
        UPDATE meta_connect_pilots
        SET status='WITHDRAWN', revision=revision+1, updated_at=clock_timestamp(),
            state_digest=NULL, state_expires_at=NULL, waba_id=NULL, phone_number_id=NULL,
            token_ciphertext=NULL, token_expires_at=NULL
        WHERE owner_id=NEW.id AND status<>'WITHDRAWN'
        RETURNING plant_id,revision
    )
    INSERT INTO meta_connect_lifecycle_events(plant_id,revision,reason)
    SELECT plant_id,revision,'owner_account_deactivated' FROM changed;
    RETURN NEW;
END;
$$;

CREATE TRIGGER meta_connect_invalidate_owner_deactivation
AFTER UPDATE OF is_active ON users
FOR EACH ROW WHEN (OLD.is_active IS TRUE AND NEW.is_active IS NOT TRUE)
EXECUTE FUNCTION meta_connect_invalidate_on_owner_deactivation();

-- Sweep stale records whose owners were already inactive before this draft
-- migration. Reactivation never restores previous consent or ciphertext.
WITH changed AS (
    UPDATE meta_connect_pilots c
    SET status='WITHDRAWN', revision=revision+1, updated_at=clock_timestamp(),
        state_digest=NULL, state_expires_at=NULL, waba_id=NULL, phone_number_id=NULL,
        token_ciphertext=NULL, token_expires_at=NULL
    FROM users u
    WHERE c.owner_id=u.id AND u.is_active IS NOT TRUE AND c.status<>'WITHDRAWN'
    RETURNING c.plant_id,c.revision
)
INSERT INTO meta_connect_lifecycle_events(plant_id,revision,reason)
SELECT plant_id,revision,'owner_account_deactivated' FROM changed;
