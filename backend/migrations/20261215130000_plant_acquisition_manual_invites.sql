-- One canonical plant record for manual WhatsApp outreach.
-- No phone, message body, Meta campaign or delivery receipt is persisted.
CREATE TABLE plant_acquisition_invites (
    plant_key TEXT PRIMARY KEY CHECK (length(plant_key) BETWEEN 7 AND 262),
    plant_label VARCHAR(160) NOT NULL CHECK (char_length(btrim(plant_label)) BETWEEN 2 AND 160),
    created_by UUID NOT NULL REFERENCES users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    confirmed_by UUID REFERENCES users(id),
    confirmed_at TIMESTAMPTZ,
    CHECK ((confirmed_at IS NULL) = (confirmed_by IS NULL))
);
CREATE INDEX plant_acquisition_invites_created ON plant_acquisition_invites(created_at DESC);
