-- Counts manual WhatsApp handoff attempts, not provider-confirmed sends.
-- Retain only the first-party plant identity or exact Google Place ID and actor.
CREATE TABLE central_field_invitations (
    plant_key TEXT NOT NULL CHECK (length(plant_key) BETWEEN 7 AND 263),
    invitation_no SMALLINT NOT NULL CHECK (invitation_no BETWEEN 1 AND 8),
    actor_id UUID NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (plant_key, invitation_no)
);
CREATE INDEX central_field_invitations_latest_idx ON central_field_invitations (created_at DESC);
