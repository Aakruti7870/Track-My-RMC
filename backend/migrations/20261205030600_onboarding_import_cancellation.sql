ALTER TABLE control_center_onboarding_imports
    ADD COLUMN cancelled_at TIMESTAMPTZ,
    ADD CONSTRAINT onboarding_import_cancelled_before_commit
        CHECK (cancelled_at IS NULL OR committed_at IS NULL),
    DROP CONSTRAINT control_center_onboarding_imports_admin_id_digest_key;

CREATE UNIQUE INDEX onboarding_import_live_digest
    ON control_center_onboarding_imports (admin_id, digest)
    WHERE cancelled_at IS NULL;
