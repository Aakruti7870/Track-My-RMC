-- Commercial promotion cycle history is independent of manual promotion enquiries.
-- No provider checkout is enabled here. Only a future verified fulfillment
-- transaction may call the internal recording function.
CREATE TABLE plant_promotion_cycle_purchases (
    plant_id UUID NOT NULL REFERENCES rmc_plants(id) ON DELETE RESTRICT,
    cycle_number BIGINT NOT NULL CHECK (cycle_number > 0),
    duration_days INTEGER NOT NULL CHECK (duration_days IN (7, 15, 30)),
    payment_id UUID NOT NULL UNIQUE REFERENCES plant_plan_payments(id) ON DELETE RESTRICT,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (plant_id, cycle_number, duration_days)
);

-- Call only after server-side verification of the immutable promotion SKU,
-- amount, currency, provider order and plant. The current legacy payment table
-- does not establish product identity. This helper is intentionally not
-- exposed by an HTTP route and does not itself activate a promotion.
-- The caller must also reserve the SKU before opening provider checkout and
-- reconcile refunds/late successes; those provider paths are not in this PR.
CREATE FUNCTION record_verified_plant_promotion_cycle(
    target_plant UUID, purchased_days INTEGER, verified_payment UUID
) RETURNS BIGINT LANGUAGE plpgsql AS $$
DECLARE
    previous plant_promotion_cycle_purchases%ROWTYPE;
    current_cycle BIGINT;
    cycle_count INTEGER;
BEGIN
    IF purchased_days IS NULL OR purchased_days NOT IN (7, 15, 30) THEN
        RAISE EXCEPTION 'Unsupported promotion duration' USING ERRCODE = '22023';
    END IF;
    -- Serialize all successful purchases for the same plant across API replicas.
    PERFORM id FROM rmc_plants WHERE id = target_plant AND is_active FOR UPDATE;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'Active plant not found' USING ERRCODE = '23503';
    END IF;
    PERFORM id FROM plant_plan_payments
        WHERE id = verified_payment AND plant_id = target_plant
          AND payment_status = 'PAID' AND paid_at IS NOT NULL FOR UPDATE;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'Matching paid plant payment required' USING ERRCODE = '23514';
    END IF;
    SELECT * INTO previous FROM plant_promotion_cycle_purchases
        WHERE payment_id = verified_payment;
    IF FOUND THEN
        IF previous.plant_id <> target_plant OR previous.duration_days <> purchased_days THEN
            RAISE EXCEPTION 'Payment already bound to another promotion' USING ERRCODE = '23505';
        END IF;
        RETURN previous.cycle_number;
    END IF;
    SELECT COALESCE(MAX(cycle_number), 1) INTO current_cycle
        FROM plant_promotion_cycle_purchases WHERE plant_id = target_plant;
    SELECT COUNT(*) INTO cycle_count FROM plant_promotion_cycle_purchases
        WHERE plant_id = target_plant AND cycle_number = current_cycle;
    IF cycle_count = 3 THEN
        current_cycle := current_cycle + 1;
    END IF;
    -- Unique primary key rejects reuse of a duration until all three are used.
    INSERT INTO plant_promotion_cycle_purchases(plant_id, cycle_number, duration_days, payment_id)
        VALUES (target_plant, current_cycle, purchased_days, verified_payment);
    RETURN current_cycle;
END;
$$;
