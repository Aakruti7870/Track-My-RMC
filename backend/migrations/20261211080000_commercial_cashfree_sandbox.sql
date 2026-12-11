-- Isolated test-mode commercial payment records; never post into production billing.
CREATE TABLE commercial_cashfree_sandbox_orders (
    id UUID PRIMARY KEY,
    plant_id UUID NOT NULL REFERENCES rmc_plants(id) ON DELETE RESTRICT,
    payer_id UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    request_key TEXT NOT NULL,
    gateway_order_id TEXT NOT NULL UNIQUE,
    sku TEXT NOT NULL CHECK (sku IN ('ESSENTIAL_1M','PROFESSIONAL_3M','BUSINESS_6M','ENTERPRISE_12M','PROMOTION_7D','PROMOTION_15D','PROMOTION_30D')),
    amount_minor BIGINT NOT NULL CHECK (amount_minor > 0),
    terms_version TEXT NOT NULL,
    accepted_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    business_name TEXT NOT NULL,
    billing_email TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'PENDING' CHECK (status IN ('PENDING','VERIFIED','EXPIRED','REVIEW')),
    session_id TEXT,
    provider_payment_id TEXT UNIQUE,
    verified_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE(payer_id,request_key),
    CHECK ((status = 'VERIFIED') = (provider_payment_id IS NOT NULL AND verified_at IS NOT NULL))
);
-- A provider timeout must not let another staff account create another order.
CREATE UNIQUE INDEX commercial_cashfree_sandbox_one_pending_per_plant
    ON commercial_cashfree_sandbox_orders(plant_id) WHERE status IN ('PENDING','REVIEW');
CREATE TABLE commercial_cashfree_sandbox_receipts (
    order_id UUID PRIMARY KEY REFERENCES commercial_cashfree_sandbox_orders(id) ON DELETE RESTRICT,
    receipt_number TEXT NOT NULL UNIQUE,
    receipt_snapshot JSONB NOT NULL,
    email_status TEXT NOT NULL DEFAULT 'PENDING' CHECK (email_status IN ('PENDING','SENDING','ACCEPTED','FAILED','UNCERTAIN')),
    email_attempts INTEGER NOT NULL DEFAULT 0,
    first_email_attempt_at TIMESTAMPTZ,
    email_available_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    email_provider_id TEXT UNIQUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
