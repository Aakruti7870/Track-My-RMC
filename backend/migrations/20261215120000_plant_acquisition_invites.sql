-- An invitation is linked to one Google Place ID and exactly one existing
-- marketing campaign. This records new invites only; no inferred historical
-- outreach, no duplicate sends, and no provider credentials in this table.
CREATE TABLE plant_acquisition_invites (
    place_id VARCHAR(100) PRIMARY KEY CHECK (place_id ~ '^[A-Za-z0-9_-]{3,100}$'),
    plant_label VARCHAR(160) NOT NULL CHECK (char_length(btrim(plant_label)) BETWEEN 2 AND 160),
    campaign_id UUID NOT NULL UNIQUE REFERENCES admin_marketing_campaign_drafts(id),
    created_by UUID NOT NULL REFERENCES users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX plant_acquisition_invites_created ON plant_acquisition_invites(created_at DESC);
