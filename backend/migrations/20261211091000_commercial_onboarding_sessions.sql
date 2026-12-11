-- Restricted, OTP-proven registration status session. This is not a user
-- session, JWT, MFA challenge, payment receipt or account entitlement.
CREATE TABLE commercial_onboarding_sessions (
    registration_id UUID PRIMARY KEY REFERENCES plant_owner_registration_requests(id) ON DELETE CASCADE,
    email TEXT NOT NULL,
    token_hash TEXT NOT NULL UNIQUE CHECK (length(token_hash)=64),
    issued_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    expires_at TIMESTAMPTZ NOT NULL,
    CHECK (expires_at > issued_at)
);
CREATE INDEX commercial_onboarding_session_expiry ON commercial_onboarding_sessions(expires_at);
