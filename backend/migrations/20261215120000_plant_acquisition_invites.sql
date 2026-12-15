-- Manual WhatsApp invitations: no Cloud API campaign or provider receipts.
CREATE TABLE plant_acquisition_invites (
    place_id VARCHAR(100) PRIMARY KEY CHECK (place_id ~ '^[A-Za-z0-9_-]{3,100}$'),
    plant_label VARCHAR(160) NOT NULL CHECK (char_length(btrim(plant_label)) BETWEEN 2 AND 160),
    recipient_phone VARCHAR(16) NOT NULL CHECK (recipient_phone ~ '^[+][1-9][0-9]{7,14}$'),
    created_by UUID NOT NULL REFERENCES users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    confirmed_by UUID REFERENCES users(id),
    confirmed_at TIMESTAMPTZ,
    CHECK ((confirmed_at IS NULL) = (confirmed_by IS NULL))
);
CREATE INDEX plant_acquisition_invites_created ON plant_acquisition_invites(created_at DESC);
