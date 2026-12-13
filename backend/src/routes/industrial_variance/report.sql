WITH scope AS (
    SELECT id FROM rmc_plants WHERE id=$1 AND owner_id=$2 AND is_active
), bounds AS (
    SELECT (statement_timestamp() AT TIME ZONE 'Asia/Kolkata')::date AS today,
           statement_timestamp() AS as_of
), batches AS (
    SELECT b.id,b.quantity,b.mix_design_id,b.mix_design_version,b.material_consumption,
           b.created_at,o.concrete_grade,
           CASE WHEN b.created_at>=((z.today-14)::timestamp AT TIME ZONE 'Asia/Kolkata')
                THEN 'FOLLOWUP' ELSE 'BASELINE' END AS period
    FROM production_batches b
    JOIN scope s ON s.id=b.plant_id JOIN orders o ON o.id=b.order_id AND o.plant_id=s.id
    CROSS JOIN bounds z
    WHERE b.created_at>=((z.today-28)::timestamp AT TIME ZONE 'Asia/Kolkata')
      AND b.created_at<(z.today::timestamp AT TIME ZONE 'Asia/Kolkata')
      AND b.mix_design_id IS NOT NULL AND b.mix_design_version IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM play_review_fixtures f
                       WHERE f.plant_id=b.plant_id OR f.user_id=b.batcher_id)
), design AS (
    SELECT b.id,b.quantity,b.mix_design_id,b.mix_design_version,b.concrete_grade,b.period,
           x.value->>'code' AS code,x.value->>'material_id' AS material_id,
           x.value->>'design_unit' AS unit,
           CASE WHEN jsonb_typeof(x.value->'design_quantity')='number'
                 THEN (x.value->>'design_quantity')::numeric END AS target
    FROM batches b CROSS JOIN LATERAL jsonb_array_elements(
      CASE WHEN jsonb_typeof(b.material_consumption)='array' THEN b.material_consumption ELSE '[]'::jsonb END
    ) x
), matched AS (
    SELECT d.*, a.actual
    FROM design d
    LEFT JOIN industrial_observations o ON o.batch_id=d.id AND o.plant_id=$1
        AND o.source_mode='PILOT' AND o.kind='batch'
    LEFT JOIN industrial_observation_reviews r ON r.device_id=o.device_id AND r.event_id=o.event_id
        AND r.outcome='ACCEPTED_FOR_ANALYSIS'
    LEFT JOIN LATERAL (
      SELECT CASE WHEN x.value->>'quantity' ~ '^[0-9]{1,9}(\.[0-9]{1,6})?$'
                   THEN (x.value->>'quantity')::numeric END AS actual
      FROM jsonb_array_elements(
        CASE WHEN jsonb_typeof(o.envelope->'payload'->'materials')='array'
             THEN o.envelope->'payload'->'materials' ELSE '[]'::jsonb END
      ) x
      WHERE r.event_id IS NOT NULL AND x.value->>'code'=d.code AND x.value->>'unit'=d.unit
      LIMIT 1
    ) a ON true
    WHERE d.code IS NOT NULL AND d.material_id IS NOT NULL AND d.target>0
      AND d.unit IN ('kg','litre')
), group_scope AS (
    SELECT mix_design_id,mix_design_version,concrete_grade,period,
           count(*) AS expected_batches,sum(quantity) AS volume_m3
    FROM batches GROUP BY mix_design_id,mix_design_version,concrete_grade,period
), totals AS (
    SELECT mix_design_id,mix_design_version,concrete_grade,code,material_id,unit,period,
        g.expected_batches,count(DISTINCT m.id) FILTER (WHERE actual IS NOT NULL) AS reviewed_batches,
        g.volume_m3,
        CASE WHEN g.expected_batches>=5 AND count(*)=g.expected_batches
                  AND count(DISTINCT m.id)=g.expected_batches AND count(actual)=g.expected_batches THEN
            sum(greatest(actual-target,0))/nullif(g.volume_m3,0)
        END AS excess_per_m3
    FROM matched m JOIN group_scope g USING(mix_design_id,mix_design_version,concrete_grade,period)
    GROUP BY mix_design_id,mix_design_version,concrete_grade,code,material_id,unit,period,g.expected_batches,g.volume_m3
), pairs AS (
    SELECT b.mix_design_id,b.mix_design_version,b.concrete_grade,b.code,b.material_id,b.unit,
           b.expected_batches AS baseline_batches,b.reviewed_batches AS baseline_reviewed,
           f.expected_batches AS followup_batches,f.reviewed_batches AS followup_reviewed,
           b.volume_m3 AS baseline_volume_m3,f.volume_m3 AS followup_volume_m3,
           b.excess_per_m3 AS baseline_excess_per_m3,f.excess_per_m3 AS followup_excess_per_m3,
           CASE WHEN b.excess_per_m3 IS NOT NULL AND f.excess_per_m3 IS NOT NULL
                THEN b.excess_per_m3-f.excess_per_m3 END AS reduction_per_m3
    FROM totals b JOIN totals f USING(mix_design_id,mix_design_version,concrete_grade,code,material_id,unit)
    WHERE b.period='BASELINE' AND f.period='FOLLOWUP'
    ORDER BY b.concrete_grade,b.mix_design_id,b.code LIMIT 100
), recent AS (
    SELECT o.device_id,o.event_id,o.batch_id,o.observed_at,o.received_at,b.batch_reference,b.quantity,
           b.mix_design_id,b.mix_design_version,
           o.envelope->'payload'->'materials' AS measured,
           CASE WHEN jsonb_typeof(b.material_consumption)='array' THEN b.material_consumption ELSE '[]'::jsonb END AS design_materials,
           r.outcome,r.evidence_reference,r.reviewed_at
    FROM industrial_observations o JOIN scope s ON s.id=o.plant_id
    JOIN production_batches b ON b.id=o.batch_id AND b.plant_id=s.id
    LEFT JOIN industrial_observation_reviews r ON r.device_id=o.device_id AND r.event_id=o.event_id
    WHERE o.source_mode='PILOT' AND o.kind='batch'
      AND NOT EXISTS (SELECT 1 FROM play_review_fixtures f
                       WHERE f.plant_id=b.plant_id OR f.user_id=b.batcher_id)
    -- Drain the pending queue oldest-first; completed reviews cannot crowd it out.
    ORDER BY (r.event_id IS NULL) DESC,
             CASE WHEN r.event_id IS NULL THEN o.received_at END ASC,
             o.received_at DESC,o.device_id,o.event_id LIMIT 30
)
SELECT jsonb_build_object(
    'as_of',z.as_of,'baseline_start',z.today-28,'followup_start',z.today-14,'end_exclusive',z.today,
    'eligible_batch_count',(SELECT count(*) FROM batches),
    'recent',coalesce((SELECT jsonb_agg(to_jsonb(r) ORDER BY (r.outcome IS NULL) DESC,
        CASE WHEN r.outcome IS NULL THEN r.received_at END ASC,
        r.received_at DESC,r.device_id,r.event_id) FROM recent r),'[]'::jsonb),
    'comparisons',coalesce((SELECT jsonb_agg(to_jsonb(p)) FROM pairs p),'[]'::jsonb),
    'method','Owner-attested pilot observations only; comparison uses same mix identity/version and material, five or more batches per period with complete matching observations. Positive excess only; not waste or certified savings.'
)
FROM scope CROSS JOIN bounds z
