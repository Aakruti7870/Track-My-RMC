WITH scope AS (
    SELECT id FROM rmc_plants WHERE id=$1 AND owner_id=$2 AND is_active
), bounds AS (
    SELECT (statement_timestamp() AT TIME ZONE 'Asia/Kolkata')::date AS today,
           statement_timestamp() AS as_of
), history AS (
    SELECT o.delivery_date AS day, sum(o.total_quantity_m3) AS volume
    FROM orders o JOIN scope s ON s.id=o.plant_id CROSS JOIN bounds b
    WHERE o.delivery_date>=b.today-28 AND o.delivery_date<b.today
      AND lower(o.status) IN ('confirmed','accepted','scheduled','preparing','in_production','produced','production_complete',
        'dispatched','in_transit','en_route','arrived','pouring','unloading','completed','delivered')
    GROUP BY o.delivery_date
), maintenance AS (
    SELECT m.id, m.registration_number, m.status,
           (SELECT max(v.recorded_at) FROM driver_vehicle_logs v
            WHERE v.plant_id=m.plant_id AND v.mixer_id=m.id
              AND v.entry_kind='maintenance' AND v.recorded_at<=b.as_of) AS last_report,
           (SELECT count(*) FROM driver_vehicle_logs v
            WHERE v.plant_id=m.plant_id AND v.mixer_id=m.id
              AND v.entry_kind='maintenance' AND v.recorded_at>=b.as_of-interval '30 days'
              AND v.recorded_at<=b.as_of) AS reports_30d
    FROM transit_mixers m JOIN scope s ON s.id=m.plant_id CROSS JOIN bounds b
    WHERE lower(m.status)<>'inactive'
    ORDER BY (lower(m.status)='maintenance') DESC,m.id LIMIT 50
), recent_loads AS (
    SELECT l.id,l.load_number,l.quantity_m3,l.status,o.id AS order_id,o.order_number,o.concrete_grade
    FROM order_loads l JOIN orders o ON o.id=l.order_id JOIN scope s ON s.id=o.plant_id
    CROSS JOIN bounds b
    WHERE l.created_at>=b.as_of-interval '30 days' AND l.created_at<=b.as_of
      AND lower(o.status) NOT IN ('draft','cancelled','rejected')
    ORDER BY l.created_at DESC,l.id LIMIT 30
), passport AS (
    SELECT l.id,l.load_number,l.quantity_m3,l.status,l.order_number,l.concrete_grade,
      (SELECT count(*) FROM production_batches p WHERE p.load_id=l.id
        AND p.order_id=l.order_id AND p.plant_id=$1) AS ledger_batches,
      (SELECT count(*) FROM batch_production_records p WHERE p.load_id=l.id
        AND p.status='COMPLETED') AS completed_batch_records,
      (SELECT count(*) FROM cube_tests t WHERE t.order_id=l.order_id AND t.load_id=l.id
        AND t.record_source='ENGINEER_INSPECTION') AS engineer_tests,
      (SELECT count(*) FROM cube_tests t WHERE t.order_id=l.order_id AND t.load_id=l.id
        AND t.record_source='ENGINEER_INSPECTION' AND t.passed IS FALSE) AS failed_tests,
      (SELECT count(*) FROM cube_tests t WHERE t.order_id=l.order_id AND t.load_id=l.id
        AND t.record_source='ENGINEER_INSPECTION' AND t.passed IS TRUE) AS passed_tests,
      (SELECT count(*) FROM cube_tests t WHERE t.order_id=l.order_id AND t.load_id=l.id
        AND t.record_source<>'ENGINEER_INSPECTION') AS legacy_tests,
      (SELECT count(*) FROM cube_tests t WHERE t.order_id=l.order_id AND t.load_id IS NULL)
        AS order_level_tests_not_attributed,
      (SELECT c.challan_number FROM challans c WHERE c.load_id=l.id) AS challan_number,
      (SELECT d.delivered_at FROM proof_of_deliveries d WHERE d.load_id=l.id) AS pod_recorded_at
    FROM recent_loads l
)
SELECT jsonb_build_object(
    'as_of',b.as_of,'method','RULE_BASED_V1',
    'demand',jsonb_build_object(
        'observed_order_days',(SELECT count(*) FROM history),
        'history_calendar_days',28,
        'historical_order_m3',(SELECT coalesce(sum(volume),0) FROM history),
        'daily_observed_order_baseline_m3',(SELECT CASE WHEN count(*)>=14 THEN round(avg(volume),2) END FROM history),
        'scheduled_order_m3_next_7_days',(SELECT coalesce(sum(o.total_quantity_m3),0)
            FROM orders o JOIN scope s ON s.id=o.plant_id WHERE o.delivery_date>=b.today
              AND o.delivery_date<b.today+7 AND lower(o.status) IN
              ('confirmed','accepted','scheduled','preparing','in_production','produced','production_complete','dispatched','in_transit','en_route','arrived','pouring','unloading')),
        'baseline_note','Mean of days with qualifying orders; missing days excluded. Not validated forecast or production instruction.'),
    'maintenance',coalesce((SELECT jsonb_agg(to_jsonb(m) || jsonb_build_object('review_signal',
        CASE WHEN lower(m.status)='maintenance' THEN 'CURRENTLY_IN_MAINTENANCE'
             WHEN m.last_report IS NULL THEN 'NO_RECORDED_MAINTENANCE'
             WHEN m.reports_30d>=2 THEN 'REPEATED_REPORTS_REVIEW'
             ELSE 'NO_RULE_TRIGGER' END) ORDER BY m.id) FROM maintenance m),'[]'::jsonb),
    'passports',coalesce((SELECT jsonb_agg(to_jsonb(p) ORDER BY p.id) FROM passport p),'[]'::jsonb)
)
FROM scope CROSS JOIN bounds b
