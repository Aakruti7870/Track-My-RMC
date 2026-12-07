ALTER TABLE plant_listing_requests ADD COLUMN welcome_whatsapp_opt_in_at TIMESTAMPTZ;

CREATE TABLE plant_owner_welcome_deliveries (
    request_id UUID NOT NULL REFERENCES plant_listing_requests(id),
    channel TEXT NOT NULL CHECK (channel IN ('email','whatsapp')),
    owner_id UUID NOT NULL REFERENCES users(id),
    status TEXT NOT NULL DEFAULT 'PENDING'
        CHECK (status IN ('PENDING', 'SENDING', 'ACCEPTED', 'SENT', 'DELIVERED', 'READ', 'FAILED', 'CANCELLED', 'UNCERTAIN')),
    attempts INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    available_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    first_attempt_at TIMESTAMPTZ,
    provider_id TEXT,
    last_error TEXT,
    PRIMARY KEY(request_id, channel),
    UNIQUE(channel, provider_id)
);
CREATE INDEX plant_owner_welcome_due_idx
    ON plant_owner_welcome_deliveries (channel, available_at, request_id)
    WHERE status IN ('PENDING', 'SENDING');

CREATE TABLE control_center_onboarding_imports (
    id UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    admin_id UUID NOT NULL REFERENCES users(id),
    digest BYTEA NOT NULL CHECK (octet_length(digest) = 32),
    preview JSONB NOT NULL,
    result JSONB,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    committed_at TIMESTAMPTZ,
    UNIQUE (admin_id, digest),
    CHECK ((result IS NULL) = (committed_at IS NULL))
);
