WITH bounds AS (
    SELECT statement_timestamp() AS as_of,
           statement_timestamp()-interval '30 days' AS since
), eligible AS (
    SELECT o.id,o.plant_id,o.sku,o.amount_minor,o.verified_at
    FROM commercial_live_orders o JOIN commercial_live_invoices i ON i.order_id=o.id
    WHERE o.status='VERIFIED'
      AND NOT EXISTS (SELECT 1 FROM play_review_fixtures f
        WHERE f.plant_id=o.plant_id OR f.user_id=o.payer_id)
), cohort AS (
    SELECT o.* FROM eligible o CROSS JOIN bounds b
    WHERE o.verified_at>=b.since AND o.verified_at<=b.as_of
), paid AS (
    SELECT e.plant_id
    FROM commercial_live_entitlements e JOIN eligible o ON o.id=e.order_id AND o.plant_id=e.plant_id
    JOIN plant_plan_subscriptions s ON s.id=e.subscription_id
    JOIN rmc_plants p ON p.id=e.plant_id CROSS JOIN bounds b
    WHERE p.is_active AND s.status='ACTIVE' AND NOT e.refund_review
      AND e.starts_at<=b.as_of AND e.ends_at>b.as_of
      AND s.current_period_start<=b.as_of AND s.current_period_end>b.as_of
      AND NOT EXISTS (SELECT 1 FROM commercial_live_refunds r WHERE r.order_id=o.id
          AND r.status NOT IN ('FAILED','CANCELLED'))
), production AS (
    SELECT p.plant_id,p.quantity FROM production_batches p CROSS JOIN bounds b
    WHERE p.created_at>=b.since AND p.created_at<=b.as_of
      AND NOT EXISTS (SELECT 1 FROM play_review_fixtures f
          WHERE f.plant_id=p.plant_id OR f.user_id=p.batcher_id)
)
SELECT jsonb_build_object(
    'as_of',b.as_of,'window_start',b.since,
    'paid_plants',(SELECT count(DISTINCT plant_id) FROM paid),
    'subscription_orders',(SELECT count(*) FROM cohort WHERE sku NOT LIKE 'PROMOTION_%'),
    'subscription_gross_minor',(SELECT coalesce(sum(amount_minor),0)::text FROM cohort WHERE sku NOT LIKE 'PROMOTION_%'),
    'promotion_gross_minor',(SELECT coalesce(sum(amount_minor),0)::text FROM cohort WHERE sku LIKE 'PROMOTION_%'),
    'known_cohort_refunds_minor',(SELECT coalesce(sum(r.amount_minor),0)::text
        FROM commercial_live_refunds r JOIN cohort o ON o.id=r.order_id WHERE r.status='SUCCESS'),
    'unlinked_registration_count',(SELECT count(*) FROM commercial_registration_orders
        WHERE provider_payment_id IS NOT NULL AND linked_order_id IS NULL),
    'unlinked_registration_minor',(SELECT coalesce(sum(amount_minor),0)::text FROM commercial_registration_orders
        WHERE provider_payment_id IS NOT NULL AND linked_order_id IS NULL),
    'production_batches',(SELECT count(*) FROM production),
    'production_plants',(SELECT count(DISTINCT plant_id) FROM production),
    'production_m3',(SELECT coalesce(sum(quantity),0)::text FROM production),
    'scope','Internal management evidence, not audited revenue, ARR, bank settlements or equipment measurements.'
) FROM bounds b
