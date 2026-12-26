-- Separate from TrackMyRMC's platform OTP WhatsApp account.
CREATE TABLE meta_connect_pilots (
    plant_id UUID PRIMARY KEY REFERENCES rmc_plants(id) ON DELETE CASCADE,
    owner_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    status TEXT NOT NULL CHECK (status IN ('REQUESTED', 'APPROVED', 'CONNECTED', 'SUSPENDED', 'WITHDRAWN')),
    revision INTEGER NOT NULL DEFAULT 1 CHECK (revision > 0),
    consent_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    state_digest BYTEA,
    state_expires_at TIMESTAMPTZ,
    waba_id TEXT UNIQUE CHECK (waba_id ~ '^[0-9]{1,32}$'),
    phone_number_id TEXT UNIQUE CHECK (phone_number_id ~ '^[0-9]{1,32}$'),
    token_ciphertext BYTEA,
    token_expires_at TIMESTAMPTZ,
    CHECK ((state_digest IS NULL) = (state_expires_at IS NULL)),
    CHECK (state_digest IS NULL OR octet_length(state_digest) = 32),
    CHECK (state_digest IS NULL OR status = 'APPROVED'),
    CHECK (
        (status = 'CONNECTED' AND waba_id IS NOT NULL AND phone_number_id IS NOT NULL AND token_ciphertext IS NOT NULL)
        OR (status <> 'CONNECTED' AND waba_id IS NULL AND phone_number_id IS NULL AND token_ciphertext IS NULL AND token_expires_at IS NULL)
    )
);
-- Raw OAuth codes/access tokens are never stored in plaintext.
