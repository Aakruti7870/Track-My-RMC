-- Internal management evidence only. Run explicitly using a read-only database
-- role against an authorized snapshot/replica. Never commit the output.
\set ON_ERROR_STOP on
BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY;
SET LOCAL statement_timeout = '30s';
SET LOCAL TIME ZONE 'UTC';
WITH
bounds AS (SELECT transaction_timestamp() AS as_of,
                  transaction_timestamp() - interval '30 days' AS since),
eligible_orders AS (
    SELECT o.id, o.plant_id, o.sku, o.amount_minor, o.verified_at
    FROM commercial_live_orders o
    JOIN commercial_live_invoices i ON i.order_id = o.id
    WHERE o.status = 'VERIFIED'
      AND NOT EXISTS (SELECT 1 FROM play_review_fixtures f
                      WHERE f.plant_id = o.plant_id OR f.user_id = o.payer_id)
),
current_paid AS (
    SELECT e.plant_id
    FROM commercial_live_entitlements e
    JOIN eligible_orders o ON o.id = e.order_id AND o.plant_id = e.plant_id
    JOIN plant_plan_subscriptions s ON s.id = e.subscription_id
    JOIN rmc_plants p ON p.id = e.plant_id
    CROSS JOIN bounds b
    WHERE p.is_active AND s.status = 'ACTIVE'
      AND NOT e.refund_review
      AND e.starts_at <= b.as_of AND e.ends_at > b.as_of
      AND s.current_period_start <= b.as_of AND s.current_period_end > b.as_of
      AND NOT EXISTS (SELECT 1 FROM commercial_live_refunds r WHERE r.order_id = o.id
                      AND r.status NOT IN ('FAILED','CANCELLED'))
),
cohort AS (
    SELECT o.* FROM eligible_orders o CROSS JOIN bounds b
    WHERE o.verified_at >= b.since AND o.verified_at <= b.as_of
),
production AS (
    SELECT p.plant_id, p.quantity FROM production_batches p CROSS JOIN bounds b
    WHERE p.created_at >= b.since AND p.created_at <= b.as_of
      AND NOT EXISTS (SELECT 1 FROM play_review_fixtures f
                      WHERE f.plant_id = p.plant_id OR f.user_id = p.batcher_id)
)
SELECT jsonb_build_object(
    'as_of_utc', b.as_of,
    'window_start_utc', b.since,
    'currency', 'INR',
    'money_unit', 'paise',
    'current_paid_active_plants_conservative', (SELECT count(DISTINCT plant_id) FROM current_paid),
    'fulfilled_invoiced_subscription_orders_30d', (SELECT count(*) FROM cohort WHERE sku NOT LIKE 'PROMOTION_%'),
    'gross_verified_invoiced_subscription_minor_30d', (SELECT coalesce(sum(amount_minor),0) FROM cohort WHERE sku NOT LIKE 'PROMOTION_%'),
    'gross_verified_invoiced_promotion_minor_30d', (SELECT coalesce(sum(amount_minor),0) FROM cohort WHERE sku LIKE 'PROMOTION_%'),
    'known_successful_refund_minor_for_30d_order_cohort', (SELECT coalesce(sum(r.amount_minor),0)
        FROM commercial_live_refunds r JOIN cohort o ON o.id = r.order_id WHERE r.status = 'SUCCESS'),
    'unlinked_verified_registration_orders_current', (SELECT count(*) FROM commercial_registration_orders r
        WHERE r.provider_payment_id IS NOT NULL AND r.linked_order_id IS NULL),
    'unlinked_verified_registration_gross_minor_current', (SELECT coalesce(sum(amount_minor),0)
        FROM commercial_registration_orders r WHERE r.provider_payment_id IS NOT NULL AND r.linked_order_id IS NULL),
    'production_ledger_batches_30d', (SELECT count(*) FROM production),
    'production_ledger_plants_30d', (SELECT count(DISTINCT plant_id) FROM production),
    'production_ledger_quantity_m3_30d', (SELECT coalesce(sum(quantity),0) FROM production),
    'limitations', jsonb_build_array(
        'Not revenue recognition, bank settlement, ARR, or audited accounts.',
        'Unlinked registration payments are separately reported, not fulfilled subscription sales.',
        'Refunds are current known evidence for the order cohort, not refund-date cash flow.',
        'Production ledger quantities are not proof of independent equipment measurement.',
        'Known Play review fixtures excluded; independently exclude other test/demo records before disclosure.'
    )
) AS internal_management_evidence
FROM bounds b;
ROLLBACK;
