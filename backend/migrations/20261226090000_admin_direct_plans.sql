-- Credit sales are not gateway transactions. Retain the original price and debtor.
CREATE TABLE admin_direct_plans (
    subscription_id uuid PRIMARY KEY REFERENCES plant_plan_subscriptions(id),
    plant_id uuid NOT NULL REFERENCES rmc_plants(id),
    owner_id uuid NOT NULL REFERENCES users(id),
    granted_by uuid NOT NULL REFERENCES users(id),
    reason text NOT NULL CHECK (length(btrim(reason)) BETWEEN 10 AND 500),
    catalog_version bigint NOT NULL REFERENCES commercial_catalog_versions(version),
    amount_minor bigint NOT NULL CHECK (amount_minor BETWEEN 100 AND 100000000),
    granted_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    collected_at timestamptz,
    collected_by uuid REFERENCES users(id),
    receipt_ref text CHECK (length(btrim(receipt_ref)) BETWEEN 6 AND 100),
    CHECK (num_nonnulls(collected_at,collected_by,receipt_ref) IN (0,3))
);
CREATE UNIQUE INDEX direct_plan_due ON admin_direct_plans(plant_id) WHERE collected_at IS NULL;
CREATE UNIQUE INDEX direct_receipt ON admin_direct_plans(lower(receipt_ref));

CREATE FUNCTION commercial_managed(target_plant uuid) RETURNS boolean LANGUAGE sql STABLE AS $$
    SELECT EXISTS(SELECT 1 FROM commercial_live_entitlements
                  WHERE plant_id=target_plant AND subscription_id IS NOT NULL)
        OR EXISTS(SELECT 1 FROM admin_direct_plans WHERE plant_id=target_plant);
$$;

CREATE OR REPLACE FUNCTION commercial_annual_allowed(target_plant uuid)
RETURNS boolean LANGUAGE sql STABLE AS $$
    SELECT (
        EXISTS(SELECT 1 FROM commercial_access_policy WHERE singleton AND NOT annual_required)
        AND NOT commercial_managed(target_plant)
    ) OR EXISTS(SELECT 1 FROM commercial_live_entitlements e
        JOIN plant_plan_subscriptions s ON s.id=e.subscription_id
        WHERE e.plant_id=target_plant AND e.sku='ENTERPRISE_12M'
          AND NOT e.refund_review AND s.status='ACTIVE'
          AND s.current_period_start<=statement_timestamp()
          AND s.current_period_end>statement_timestamp()
          AND e.starts_at<=statement_timestamp() AND e.ends_at>statement_timestamp())
    OR EXISTS(SELECT 1 FROM admin_direct_plans d
        JOIN plant_plan_subscriptions s ON s.id=d.subscription_id AND s.plant_id=d.plant_id
        JOIN plant_subscription_plans p ON p.id=s.plan_id
        WHERE d.plant_id=target_plant AND p.plan_code='ENTERPRISE_12M'
          AND s.status='ACTIVE' AND s.current_period_start<=statement_timestamp()
          AND s.current_period_end>statement_timestamp());
$$;

-- Serialize with catalog publishing, owner checkout, and provider fulfillment.
CREATE FUNCTION grant_direct_plan(target uuid, debtor uuid, actor uuid, package text,
    expected_version bigint, justification text) RETURNS uuid LANGUAGE plpgsql AS $$
DECLARE
    months integer;
    title text;
    price bigint;
    plan uuid;
    sub uuid;
    starts timestamptz;
BEGIN
    PERFORM pg_advisory_xact_lock(184,20261211);
    PERFORM 1 FROM rmc_plants p JOIN users u ON u.id=p.owner_id
      WHERE p.id=target AND p.is_active AND u.id=debtor AND u.is_active
        AND u.role IN ('owner','plant_owner') AND nullif(btrim(u.email),'') IS NOT NULL
        AND EXISTS(SELECT 1 FROM plant_listing_requests WHERE plant_id=target AND status='APPROVED')
        AND NOT EXISTS(SELECT 1 FROM play_review_fixtures WHERE plant_id=target OR user_id=debtor)
      FOR UPDATE OF p,u;
    IF NOT FOUND OR NOT EXISTS(SELECT 1 FROM users WHERE id=actor AND role='central_admin' AND is_active)
      OR EXISTS(SELECT 1 FROM plant_plan_subscriptions WHERE plant_id=target
                AND status='ACTIVE' AND current_period_end>clock_timestamp())
      OR EXISTS(SELECT 1 FROM admin_direct_plans WHERE plant_id=target AND collected_at IS NULL)
      OR EXISTS(SELECT 1 FROM commercial_live_orders WHERE plant_id=target AND status IN ('PENDING','REVIEW'))
      OR EXISTS(SELECT 1 FROM commercial_registration_orders o JOIN users u ON u.id=debtor
                WHERE o.billing_email=lower(u.email) AND o.status<>'LINKED')
    THEN RETURN NULL; END IF;

    SELECT v.duration,v.label,c.prices[v.pos] INTO months,title,price
      FROM (SELECT * FROM commercial_catalog_versions ORDER BY version DESC LIMIT 1) c
      CROSS JOIN (VALUES ('ESSENTIAL_1M',1,'Essential Monthly',1),
        ('PROFESSIONAL_3M',3,'Professional Quarterly',2),('BUSINESS_6M',6,'Business Plus',3),
        ('ENTERPRISE_12M',12,'Enterprise 360 Annual',4)) v(code,duration,label,pos)
      WHERE c.version=expected_version AND v.code=package;
    IF price IS NULL THEN RETURN NULL; END IF;
    INSERT INTO plant_subscription_plans(plan_code,name,monthly_price,features,is_active)
      VALUES(package,title,round(price::numeric/(100*months),2),'[]'::jsonb,TRUE)
      ON CONFLICT(plan_code) DO NOTHING;
    SELECT id INTO plan FROM plant_subscription_plans WHERE plan_code=package AND is_active FOR SHARE;
    IF NOT FOUND THEN RETURN NULL; END IF;
    starts := clock_timestamp();
    INSERT INTO plant_plan_subscriptions(plant_id,plan_id,status,current_period_start,current_period_end)
      VALUES(target,plan,'ACTIVE',starts,
        ((starts AT TIME ZONE 'Asia/Kolkata') + make_interval(months => months)) AT TIME ZONE 'Asia/Kolkata')
      RETURNING id INTO sub;
    INSERT INTO admin_direct_plans(subscription_id,plant_id,owner_id,granted_by,reason,catalog_version,amount_minor)
      VALUES(sub,target,debtor,actor,justification,expected_version,price);
    INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
      VALUES(actor,'direct_plan.grant','plant',target::text,jsonb_build_object(
        'subscription_id',sub,'owner_id',debtor,'sku',package,'amount_minor',price,'reason',justification));
    RETURN sub;
END;
$$;

-- Both reminder creation and last-minute delivery checks use the same term.
CREATE VIEW commercial_renewal_expiries AS
SELECT s.plant_id, MAX(s.current_period_end) AS expiry
FROM plant_plan_subscriptions s
JOIN (
    SELECT plant_id,subscription_id FROM commercial_live_entitlements
    WHERE subscription_id IS NOT NULL AND NOT refund_review
    UNION ALL
    SELECT plant_id,subscription_id FROM admin_direct_plans
) e ON e.plant_id=s.plant_id AND e.subscription_id=s.id
WHERE s.status='ACTIVE'
GROUP BY s.plant_id;
