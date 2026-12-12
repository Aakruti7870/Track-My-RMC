-- Commercial launch can require an annual entitlement for every adaptive
-- workspace. Existing single-role employment and historical records are not
-- modified. Before approved launch, preserve the legacy authorization policy.
CREATE TABLE commercial_access_policy (
    singleton BOOLEAN PRIMARY KEY DEFAULT TRUE CHECK (singleton),
    annual_required BOOLEAN NOT NULL DEFAULT FALSE,
    activated_at TIMESTAMPTZ,
    CHECK (annual_required=(activated_at IS NOT NULL))
);
INSERT INTO commercial_access_policy(singleton) VALUES(TRUE);

CREATE OR REPLACE FUNCTION commercial_annual_allowed(target_plant UUID)
RETURNS BOOLEAN LANGUAGE sql STABLE AS $$
    SELECT (
        EXISTS(SELECT 1 FROM commercial_access_policy WHERE singleton AND NOT annual_required)
        AND NOT EXISTS(SELECT 1 FROM commercial_live_entitlements e
            WHERE e.plant_id=target_plant AND e.subscription_id IS NOT NULL)
    ) OR EXISTS(SELECT 1 FROM commercial_live_entitlements e
        JOIN plant_plan_subscriptions s ON s.id=e.subscription_id
        WHERE e.plant_id=target_plant AND e.sku='ENTERPRISE_12M'
          AND NOT e.refund_review AND s.status='ACTIVE'
          AND s.current_period_start<=statement_timestamp()
          AND s.current_period_end>statement_timestamp()
          AND e.starts_at<=statement_timestamp() AND e.ends_at>statement_timestamp());
$$;
