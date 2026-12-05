-- Planning only: these records must never be used as effective authorization.
CREATE TABLE plant_staff_workspace_drafts (
    plant_id UUID PRIMARY KEY REFERENCES rmc_plants(id) ON DELETE CASCADE,
    version BIGINT NOT NULL CHECK (version > 0),
    requested_mode TEXT NOT NULL CHECK (requested_mode IN ('STANDARD','MULTI_ROLE')),
    assignments JSONB NOT NULL CHECK (jsonb_typeof(assignments) = 'array'),
    updated_by UUID NOT NULL REFERENCES users(id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp()
);
