-- Clear expired SDK signup state from the local Connect tables only.
ALTER TABLE meta_connect_lifecycle_events
    DROP CONSTRAINT meta_connect_lifecycle_events_reason_check;
ALTER TABLE meta_connect_lifecycle_events
    ADD CONSTRAINT meta_connect_lifecycle_events_reason_check
    CHECK (reason IN ('plant_ownership_or_activity_changed','grant_expired',
                      'owner_account_deactivated','signup_state_expired'));

-- Called under the plant lock. Preserve the admin's approval if only the
-- short-lived signup nonce has expired; the owner must start a fresh signup.
CREATE OR REPLACE FUNCTION meta_connect_expire_for_plant(target_plant UUID) RETURNS void LANGUAGE sql AS $$
    WITH changed AS (
        UPDATE meta_connect_pilots
        SET status=CASE WHEN status='CONNECTED' THEN 'REAUTH_REQUIRED' ELSE status END,
            revision=revision+1, updated_at=clock_timestamp(),
            state_digest=NULL, state_expires_at=NULL, waba_id=NULL, phone_number_id=NULL,
            token_ciphertext=NULL, token_expires_at=NULL
        WHERE plant_id=target_plant AND (
            (status='CONNECTED' AND token_expires_at<=clock_timestamp()) OR
            (status='APPROVED' AND state_expires_at<=clock_timestamp())
        )
        RETURNING plant_id,revision,status
    )
    INSERT INTO meta_connect_lifecycle_events(plant_id,revision,reason)
    SELECT plant_id,revision,CASE WHEN status='REAUTH_REQUIRED' THEN 'grant_expired'
                                  ELSE 'signup_state_expired' END
    FROM changed;
$$;

-- Existing expired digests must not wait for the opt-in cleanup worker.
WITH changed AS (
    UPDATE meta_connect_pilots
    SET revision=revision+1, updated_at=clock_timestamp(),
        state_digest=NULL, state_expires_at=NULL
    WHERE status='APPROVED' AND state_expires_at<=clock_timestamp()
    RETURNING plant_id,revision
)
INSERT INTO meta_connect_lifecycle_events(plant_id,revision,reason)
SELECT plant_id,revision,'signup_state_expired' FROM changed;
