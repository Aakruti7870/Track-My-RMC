-- Explicit, versioned read-only multi-role grants. Never changes users.role or
-- the canonical staff slot. Assignment generation and owner identity bind grants
-- to the currently approved employment relationship.
-- Owner-approved, versioned grant bound to the exact employment generation.
CREATE TABLE plant_staff_adaptive_owner_approvals (
    plant_id UUID NOT NULL REFERENCES rmc_plants(id) ON DELETE CASCADE,
    draft_version BIGINT NOT NULL CHECK (draft_version > 0),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    assignment_id UUID NOT NULL,
    owner_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    modules TEXT[] NOT NULL CHECK (cardinality(modules) BETWEEN 1 AND 20 AND
        modules <@ ARRAY['dispatch_queue','fleet_availability','challan_gate_pass','material_inventory','billing_ledger','payroll','production_queue','quality_register','mix_designs','diesel_ledger','suppliers','purchases','quotations','expenses','rate_cards','workforce','incidents','plant_reports','driver_roster','employee_master']::text[]),
    approved_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (plant_id,draft_version,user_id)
);
CREATE TABLE plant_staff_adaptive_workspaces (
    plant_id UUID NOT NULL REFERENCES rmc_plants(id) ON DELETE CASCADE,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    assignment_id UUID NOT NULL,
    owner_id UUID NOT NULL REFERENCES users(id),
    draft_version BIGINT NOT NULL CHECK (draft_version > 0),
    label TEXT NOT NULL CHECK (char_length(label) BETWEEN 1 AND 80),
    modules TEXT[] NOT NULL CHECK (
        cardinality(modules) BETWEEN 1 AND 20 AND
        modules <@ ARRAY['dispatch_queue','fleet_availability','challan_gate_pass','material_inventory','billing_ledger','payroll','production_queue','quality_register','mix_designs','diesel_ledger','suppliers','purchases','quotations','expenses','rate_cards','workforce','incidents','plant_reports','driver_roster','employee_master']::text[]
    ),
    activated_by UUID NOT NULL REFERENCES users(id),
    activated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (plant_id,user_id),
    UNIQUE (user_id),
    FOREIGN KEY (plant_id,draft_version,user_id)
        REFERENCES plant_staff_adaptive_owner_approvals(plant_id,draft_version,user_id) ON DELETE CASCADE
);

-- A removed, suspended, reassigned or re-enrolled employee must never regain a
-- previous workspace simply because their account becomes active again.
CREATE FUNCTION invalidate_adaptive_staff_assignment() RETURNS TRIGGER AS $$
BEGIN
    DELETE FROM plant_staff_adaptive_owner_approvals
        WHERE plant_id=OLD.plant_id AND user_id=OLD.user_id;
    RETURN OLD;
END;
$$ LANGUAGE plpgsql;
CREATE TRIGGER adaptive_staff_assignment_changed
    AFTER UPDATE OF role, assignment_id, is_active, removed_at, employment_status ON plant_staff
    FOR EACH ROW WHEN (
        OLD.role IS DISTINCT FROM NEW.role OR
        OLD.assignment_id IS DISTINCT FROM NEW.assignment_id OR
        OLD.is_active IS DISTINCT FROM NEW.is_active OR
        OLD.removed_at IS DISTINCT FROM NEW.removed_at OR
        OLD.employment_status IS DISTINCT FROM NEW.employment_status
    ) EXECUTE FUNCTION invalidate_adaptive_staff_assignment();
CREATE TRIGGER adaptive_staff_assignment_deleted AFTER DELETE ON plant_staff
    FOR EACH ROW EXECUTE FUNCTION invalidate_adaptive_staff_assignment();

CREATE FUNCTION invalidate_adaptive_plant() RETURNS TRIGGER AS $$
BEGIN
    DELETE FROM plant_staff_adaptive_owner_approvals WHERE plant_id=OLD.id;
    RETURN OLD;
END;
$$ LANGUAGE plpgsql;
CREATE TRIGGER adaptive_plant_changed AFTER UPDATE OF owner_id,is_active ON rmc_plants
    FOR EACH ROW WHEN (OLD.owner_id IS DISTINCT FROM NEW.owner_id OR
        OLD.is_active IS DISTINCT FROM NEW.is_active)
    EXECUTE FUNCTION invalidate_adaptive_plant();

CREATE FUNCTION invalidate_adaptive_identity() RETURNS TRIGGER AS $$
BEGIN
    DELETE FROM plant_staff_adaptive_owner_approvals WHERE user_id=OLD.id OR owner_id=OLD.id;
    RETURN OLD;
END;
$$ LANGUAGE plpgsql;
CREATE TRIGGER adaptive_identity_changed AFTER UPDATE OF role,is_active,work_email_verified_at,email ON users
    FOR EACH ROW WHEN (OLD.role IS DISTINCT FROM NEW.role OR
        OLD.is_active IS DISTINCT FROM NEW.is_active OR
        (OLD.work_email_verified_at IS NOT NULL AND NEW.work_email_verified_at IS NULL) OR
        OLD.email IS DISTINCT FROM NEW.email)
    EXECUTE FUNCTION invalidate_adaptive_identity();

CREATE FUNCTION invalidate_adaptive_mfa() RETURNS TRIGGER AS $$
BEGIN
    DELETE FROM plant_staff_adaptive_owner_approvals WHERE user_id=OLD.user_id OR owner_id=OLD.user_id;
    RETURN OLD;
END;
$$ LANGUAGE plpgsql;
CREATE TRIGGER adaptive_mfa_deleted AFTER DELETE ON user_totp_credentials
    FOR EACH ROW EXECUTE FUNCTION invalidate_adaptive_mfa();
CREATE TRIGGER adaptive_mfa_disabled AFTER UPDATE OF is_enabled ON user_totp_credentials
    FOR EACH ROW WHEN (OLD.is_enabled AND NOT NEW.is_enabled)
    EXECUTE FUNCTION invalidate_adaptive_mfa();

-- Revoking the approved onboarding record invalidates the allocation, even if
-- the plant subsequently returns to an approved state.
CREATE FUNCTION invalidate_adaptive_listing() RETURNS TRIGGER AS $$
BEGIN
    IF OLD.plant_id IS NOT NULL AND OLD.status='APPROVED' THEN
        DELETE FROM plant_staff_adaptive_owner_approvals WHERE plant_id=OLD.plant_id;
    END IF;
    RETURN OLD;
END;
$$ LANGUAGE plpgsql;
CREATE TRIGGER adaptive_listing_changed AFTER UPDATE OF status,plant_id ON plant_listing_requests
    FOR EACH ROW WHEN (OLD.status IS DISTINCT FROM NEW.status OR OLD.plant_id IS DISTINCT FROM NEW.plant_id)
    EXECUTE FUNCTION invalidate_adaptive_listing();
CREATE TRIGGER adaptive_listing_deleted AFTER DELETE ON plant_listing_requests
    FOR EACH ROW EXECUTE FUNCTION invalidate_adaptive_listing();

-- Explicit standard denies take precedence; overlapping permission changes
-- invalidate the entire employee allocation and any pending approval.
CREATE FUNCTION invalidate_adaptive_standard_permission() RETURNS TRIGGER AS $$
BEGIN
    IF TG_OP <> 'INSERT' THEN
        DELETE FROM plant_staff_adaptive_owner_approvals
        WHERE plant_id=OLD.plant_id AND user_id=OLD.user_id AND OLD.module_key=ANY(modules);
    END IF;
    IF TG_OP <> 'DELETE' THEN
        DELETE FROM plant_staff_adaptive_owner_approvals
        WHERE plant_id=NEW.plant_id AND user_id=NEW.user_id AND NEW.module_key=ANY(modules);
    END IF;
    RETURN NULL;
END;
$$ LANGUAGE plpgsql;
CREATE TRIGGER adaptive_standard_permission_changed
    AFTER INSERT OR UPDATE OR DELETE ON plant_staff_module_permissions
    FOR EACH ROW EXECUTE FUNCTION invalidate_adaptive_standard_permission();
