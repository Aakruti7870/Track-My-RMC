-- Do not alter prior commercial orders or historical reconciliation.
-- Only the current, verified owner may create a new live commercial order.
CREATE FUNCTION commercial_live_require_owner() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM id FROM rmc_plants WHERE id=NEW.plant_id AND is_active FOR UPDATE;
    IF NOT FOUND OR NOT EXISTS(
        SELECT 1 FROM rmc_plants p JOIN users u ON u.id=p.owner_id
        WHERE p.id=NEW.plant_id AND u.id=NEW.payer_id AND u.is_active
          AND u.role IN ('owner','plant_owner') AND u.work_email_verified_at IS NOT NULL
    ) THEN
        RAISE EXCEPTION 'Only the verified registered plant owner may create commercial orders'
            USING ERRCODE='23514';
    END IF;
    RETURN NEW;
END;
$$;

CREATE TRIGGER commercial_live_owner_purchase_guard BEFORE INSERT ON commercial_live_orders
    FOR EACH ROW EXECUTE FUNCTION commercial_live_require_owner();
