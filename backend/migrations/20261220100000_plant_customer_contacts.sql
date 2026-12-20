-- Local address book only. No user, OTP identity, KYC or order is created.
CREATE TABLE plant_customer_contacts (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    plant_id UUID NOT NULL REFERENCES rmc_plants(id) ON DELETE CASCADE,
    name TEXT NOT NULL CHECK (char_length(name) BETWEEN 1 AND 120),
    phone_e164 VARCHAR(16) NOT NULL CHECK (phone_e164 ~ '^[+][1-9][0-9]{9,14}$'),
    created_by UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    consent_at TIMESTAMPTZ,
    consent_by UUID REFERENCES users(id) ON DELETE SET NULL,
    sender_phone_id TEXT,
    provider_message_id TEXT UNIQUE,
    invite_status TEXT NOT NULL CHECK (invite_status IN
      ('not_requested','pending','skipped','sending','accepted','sent','delivered','read','failed','uncertain')),
    attempted_at TIMESTAMPTZ,
    UNIQUE (plant_id,phone_e164),
    CHECK (invite_status IN ('not_requested','skipped') OR
           (consent_at IS NOT NULL AND sender_phone_id IS NOT NULL))
);
CREATE INDEX plant_customer_invite_queue ON plant_customer_contacts(consent_at)
    WHERE invite_status IN ('pending','sending');
