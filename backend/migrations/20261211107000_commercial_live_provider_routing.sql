-- Preserve existing merchant order references. Razorpay references are unique
-- receipts (36 characters); provider order IDs are stored in session_id.
-- Provider assignment derives from the immutable merchant order reference,
-- never the current default provider or a client-supplied preference.
ALTER TABLE commercial_live_orders ADD CONSTRAINT commercial_live_provider_identity
CHECK (gateway_order_id !~ '^rz[lr]_' OR
    (gateway_order_id ~ '^rz[lr]_[0-9a-f]{32}$'
     AND (session_id IS NULL OR session_id ~ '^order_[A-Za-z0-9]{1,80}$')
     AND (provider_payment_id IS NULL OR (session_id IS NOT NULL AND provider_payment_id ~ '^pay_[A-Za-z0-9]{1,80}$'))));
ALTER TABLE commercial_registration_orders ADD CONSTRAINT commercial_registration_provider_identity
CHECK (gateway_order_id !~ '^rzr_' OR
    (gateway_order_id ~ '^rzr_[0-9a-f]{32}$'
     AND (session_id IS NULL OR session_id ~ '^order_[A-Za-z0-9]{1,80}$')
     AND (provider_payment_id IS NULL OR (session_id IS NOT NULL AND provider_payment_id ~ '^pay_[A-Za-z0-9]{1,80}$'))));
CREATE UNIQUE INDEX commercial_live_razorpay_order ON commercial_live_orders(session_id)
    WHERE gateway_order_id ~ '^rz[lr]_[0-9a-f]{32}$' AND session_id IS NOT NULL;
CREATE UNIQUE INDEX commercial_registration_razorpay_order ON commercial_registration_orders(session_id)
    WHERE gateway_order_id ~ '^rzr_[0-9a-f]{32}$' AND session_id IS NOT NULL;
ALTER TABLE commercial_refund_requests DROP CONSTRAINT commercial_refund_requests_payment_id_check;
ALTER TABLE commercial_refund_requests ADD CONSTRAINT commercial_refund_provider_payment_identity
CHECK ((gateway_order_id ~ '^rz[lr]_[0-9a-f]{32}$' AND payment_id ~ '^pay_[A-Za-z0-9]{1,80}$')
    OR (gateway_order_id !~ '^rz[lr]_[0-9a-f]{32}$' AND payment_id ~ '^[0-9]{1,100}$'));

CREATE OR REPLACE FUNCTION commercial_live_order_immutable() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF (to_jsonb(NEW)-ARRAY['status','session_id','provider_payment_id','verified_at','next_reconcile_at'])
       IS DISTINCT FROM
       (to_jsonb(OLD)-ARRAY['status','session_id','provider_payment_id','verified_at','next_reconcile_at']) THEN
        RAISE EXCEPTION 'Commercial order identity is immutable' USING ERRCODE='23514';
    END IF;
    IF OLD.gateway_order_id ~ '^rz[lr]_[0-9a-f]{32} AND (NEW.status IS DISTINCT FROM OLD.status OR
        NEW.provider_payment_id IS DISTINCT FROM OLD.provider_payment_id OR
        NEW.verified_at IS DISTINCT FROM OLD.verified_at) THEN
        RAISE EXCEPTION 'Verified payment identity is immutable' USING ERRCODE='23514';
    END IF;
    RETURN NEW;
END;
$$; AND OLD.session_id IS NOT NULL
       AND NEW.session_id IS DISTINCT FROM OLD.session_id THEN
        RAISE EXCEPTION 'Razorpay order identity is immutable' USING ERRCODE='23514';
    END IF;
    IF OLD.status='VERIFIED' AND (NEW.status IS DISTINCT FROM OLD.status OR
        NEW.provider_payment_id IS DISTINCT FROM OLD.provider_payment_id OR
        NEW.verified_at IS DISTINCT FROM OLD.verified_at) THEN
        RAISE EXCEPTION 'Verified payment identity is immutable' USING ERRCODE='23514';
    END IF;
    RETURN NEW;
END;
$$;

CREATE OR REPLACE FUNCTION commercial_registration_order_guard() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE expected BIGINT;
BEGIN
    IF TG_OP='INSERT' THEN
        SELECT prices[CASE NEW.sku WHEN 'ESSENTIAL_1M' THEN 1 WHEN 'PROFESSIONAL_3M' THEN 2
            WHEN 'BUSINESS_6M' THEN 3 WHEN 'ENTERPRISE_12M' THEN 4 END]
            INTO expected FROM commercial_catalog_versions WHERE version=NEW.catalog_version;
        IF expected IS DISTINCT FROM NEW.amount_minor OR NEW.status<>'PENDING'
            OR NEW.gateway_order_id NOT IN ('trmc_reg_'||replace(NEW.id::text,'-',''),'rzr_'||replace(NEW.id::text,'-',''))
            OR NOT EXISTS(SELECT 1 FROM plant_owner_registration_requests r
                JOIN commercial_onboarding_sessions s ON s.registration_id=r.id
                WHERE r.id=NEW.registration_id AND r.email=NEW.billing_email
                AND r.whatsapp_number=NEW.billing_phone AND r.business_name=NEW.billing_name
                AND r.business_address=NEW.billing_address AND r.status IN ('PENDING','CONTACTED')
                AND s.email=r.email AND s.expires_at>clock_timestamp()) THEN
            RAISE EXCEPTION 'Invalid registration payment reservation' USING ERRCODE='23514';
        END IF;
    ELSE
        IF (to_jsonb(NEW)-ARRAY['status','session_id','provider_payment_id','verified_at','next_reconcile_at','linked_order_id'])
           IS DISTINCT FROM
           (to_jsonb(OLD)-ARRAY['status','session_id','provider_payment_id','verified_at','next_reconcile_at','linked_order_id'])
           OR (OLD.provider_payment_id IS NOT NULL AND
               (NEW.provider_payment_id IS DISTINCT FROM OLD.provider_payment_id OR NEW.verified_at IS DISTINCT FROM OLD.verified_at))
           OR (OLD.gateway_order_id ~ '^rzr_[0-9a-f]{32} THEN
            RAISE EXCEPTION 'Immutable registration payment evidence' USING ERRCODE='23514';
        END IF;
    END IF;
    RETURN NEW;
END;
$$; AND OLD.session_id IS NOT NULL
               AND NEW.session_id IS DISTINCT FROM OLD.session_id)
           OR (OLD.status='LINKED' AND NEW IS DISTINCT FROM OLD) THEN
            RAISE EXCEPTION 'Immutable registration payment evidence' USING ERRCODE='23514';
        END IF;
    END IF;
    RETURN NEW;
END;
$$;

CREATE OR REPLACE FUNCTION commercial_live_post_verified(target_order UUID, payment_ref TEXT)
RETURNS UUID LANGUAGE plpgsql AS $$
DECLARE
    o commercial_live_orders%ROWTYPE;
    plant UUID;
    payment UUID;
    sub UUID;
    promo UUID;
    plan UUID;
    days INTEGER;
    months INTEGER;
    starts TIMESTAMPTZ;
    ends TIMESTAMPTZ;
    paid TIMESTAMPTZ := clock_timestamp();
    fiscal INTEGER;
    seq BIGINT;
    invoice TEXT;
    snapshot JSONB;
BEGIN
    SELECT plant_id INTO plant FROM commercial_live_orders WHERE id=target_order;
    PERFORM id FROM rmc_plants WHERE id=plant AND is_active FOR UPDATE;
    IF NOT FOUND THEN RAISE EXCEPTION 'Inactive commercial plant requires review' USING ERRCODE='23514'; END IF;
    SELECT * INTO STRICT o FROM commercial_live_orders WHERE id=target_order FOR UPDATE;
    IF o.status='VERIFIED' THEN
        IF o.provider_payment_id<>payment_ref THEN RAISE EXCEPTION 'Payment identity mismatch' USING ERRCODE='23514'; END IF;
        RETURN o.id;
    END IF;
    IF payment_ref IS NULL OR NOT (
        (o.gateway_order_id ~ '^rz[lr]_[0-9a-f]{32} OR NOT EXISTS(
        SELECT 1 FROM plant_listing_requests WHERE plant_id=plant AND status='APPROVED') THEN
        RAISE EXCEPTION 'Invalid verified payment or plant approval' USING ERRCODE='23514';
    END IF;
    days := CASE o.sku WHEN 'PROMOTION_7D' THEN 7 WHEN 'PROMOTION_15D' THEN 15 WHEN 'PROMOTION_30D' THEN 30 END;
    months := CASE o.sku WHEN 'ESSENTIAL_1M' THEN 1 WHEN 'PROFESSIONAL_3M' THEN 3
        WHEN 'BUSINESS_6M' THEN 6 WHEN 'ENTERPRISE_12M' THEN 12 END;
    INSERT INTO plant_plan_payments(plant_id,order_number,amount,gateway_order_id,payment_status,paid_at)
        VALUES(plant,o.gateway_order_id,o.amount_minor::numeric/100,o.gateway_order_id,'PAID',paid)
        RETURNING id INTO payment;
    IF days IS NULL THEN
        SELECT GREATEST(paid,COALESCE(MAX(current_period_end),paid)) INTO starts
          FROM plant_plan_subscriptions WHERE plant_id=plant AND status='ACTIVE';
        ends := ((starts AT TIME ZONE 'Asia/Kolkata') + make_interval(months => months)) AT TIME ZONE 'Asia/Kolkata';
        INSERT INTO plant_subscription_plans(plan_code,name,monthly_price,features,is_active)
        VALUES(o.sku,CASE o.sku WHEN 'ESSENTIAL_1M' THEN 'Essential Monthly'
            WHEN 'PROFESSIONAL_3M' THEN 'Professional Quarterly'
            WHEN 'BUSINESS_6M' THEN 'Business Plus' ELSE 'Enterprise 360 Annual' END,
            round(o.amount_minor::numeric/(100*months),2),'[]'::jsonb,TRUE)
        ON CONFLICT(plan_code) DO NOTHING;
        SELECT id INTO STRICT plan FROM plant_subscription_plans WHERE plan_code=o.sku;
        INSERT INTO plant_plan_subscriptions(plant_id,plan_id,status,current_period_start,current_period_end)
        VALUES(plant,plan,'ACTIVE',starts,ends) RETURNING id INTO sub;
    ELSE
        PERFORM record_verified_plant_promotion_cycle(plant,days,payment);
        SELECT GREATEST(paid,COALESCE(ends_at,paid)) INTO starts FROM plant_promotions
            WHERE plant_id=plant AND status NOT IN ('PAUSED','REVOKED') AND
            NOT (status='ACTIVE' AND ends_at IS NULL) FOR UPDATE;
        IF NOT FOUND THEN
            IF EXISTS(SELECT 1 FROM plant_promotions WHERE plant_id=plant) THEN
                RAISE EXCEPTION 'Promotion requires review' USING ERRCODE='23514';
            END IF;
            starts := paid;
        END IF;
        ends := starts + make_interval(days => days);
        INSERT INTO plant_promotions(plant_id,radius_km,status,starts_at,ends_at,audit_reason)
        VALUES(plant,30,'ACTIVE',paid,ends,'Verified commercial payment')
        ON CONFLICT(plant_id) DO UPDATE SET ends_at=EXCLUDED.ends_at,status='ACTIVE',
            starts_at=CASE WHEN plant_promotions.status='ACTIVE' AND plant_promotions.ends_at>paid
                THEN plant_promotions.starts_at ELSE paid END,
            audit_reason='Verified commercial payment',updated_at=paid
        RETURNING id INTO promo;
    END IF;
    INSERT INTO commercial_live_entitlements(order_id,plant_id,payment_id,subscription_id,promotion_id,starts_at,ends_at,sku)
        VALUES(o.id,plant,payment,sub,promo,starts,ends,o.sku);
    UPDATE commercial_live_orders SET status='VERIFIED',provider_payment_id=payment_ref,verified_at=paid,
        next_reconcile_at=paid+INTERVAL '1 hour' WHERE id=o.id;
    fiscal := EXTRACT(YEAR FROM (paid AT TIME ZONE 'Asia/Kolkata') - INTERVAL '3 months')::integer;
    INSERT INTO commercial_invoice_sequences(fiscal_year,last_number) VALUES(fiscal,1)
    ON CONFLICT(fiscal_year) DO UPDATE SET last_number=commercial_invoice_sequences.last_number+1
    RETURNING last_number INTO seq;
    invoice := 'TMR-'||right(fiscal::text,2)||'-'||lpad(seq::text,8,'0');
    snapshot := jsonb_build_object('document_type','COMMERCIAL_INVOICE','invoice_number',invoice,
        'issued_at',paid,'seller_name',o.seller_name,'seller_address',o.seller_address,
        'buyer_name',o.billing_name,'buyer_address',o.billing_address,'buyer_email',o.billing_email,
        'sku',o.sku,'currency','INR','subtotal_minor',o.amount_minor,'gst_minor',0,'total_minor',o.amount_minor,
        'tax_mode',o.tax_mode,'payment_id',payment_ref,'gateway_order_id',o.gateway_order_id,
        'payment_provider',CASE WHEN o.gateway_order_id ~ '^rz[lr]_[0-9a-f]{32}
        'starts_at',starts,'ends_at',ends,'catalog_version',o.catalog_version,'terms_version',o.terms_version);
    INSERT INTO commercial_live_invoices(order_id,invoice_number,issued_at,snapshot)
        VALUES(o.id,invoice,paid,snapshot);
    INSERT INTO commercial_live_outbox(event_key,plant_id,order_id,recipient_user,recipient,subject,body)
    VALUES('invoice/'||o.id,plant,o.id,o.payer_id,o.billing_email,
        'TrackMyRMC payment confirmed - '||invoice,
        'Payment verified. Commercial invoice '||invoice||E'\nSeller: '||o.seller_name||E'\n'||o.seller_address||
        E'\nBuyer: '||o.billing_name||E'\n'||o.billing_address||E'\nPackage: '||o.sku||
        E'\nPaid INR: '||to_char(o.amount_minor::numeric/100,'FM999999990.00')||E'\nGST not collected. Not a GST tax invoice.'||
        E'\nPayment reference: '||payment_ref||E'\nService period: '||(starts AT TIME ZONE 'Asia/Kolkata')::text||
        ' IST to '||(ends AT TIME ZONE 'Asia/Kolkata')::text||E' IST\nSupport: +91 74982 86760 / support@trackmyrmc.com');
    INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
        VALUES(o.payer_id,'commercial.payment.verified','commercial_order',o.id::text,
        jsonb_build_object('plant_id',plant,'invoice',invoice,'amount_minor',o.amount_minor,'sku',o.sku));
    RETURN o.id;
END;
$$; AND payment_ref ~ '^pay_[A-Za-z0-9]{1,80} OR NOT EXISTS(
        SELECT 1 FROM plant_listing_requests WHERE plant_id=plant AND status='APPROVED') THEN
        RAISE EXCEPTION 'Invalid verified payment or plant approval' USING ERRCODE='23514';
    END IF;
    days := CASE o.sku WHEN 'PROMOTION_7D' THEN 7 WHEN 'PROMOTION_15D' THEN 15 WHEN 'PROMOTION_30D' THEN 30 END;
    months := CASE o.sku WHEN 'ESSENTIAL_1M' THEN 1 WHEN 'PROFESSIONAL_3M' THEN 3
        WHEN 'BUSINESS_6M' THEN 6 WHEN 'ENTERPRISE_12M' THEN 12 END;
    INSERT INTO plant_plan_payments(plant_id,order_number,amount,gateway_order_id,payment_status,paid_at)
        VALUES(plant,o.gateway_order_id,o.amount_minor::numeric/100,o.gateway_order_id,'PAID',paid)
        RETURNING id INTO payment;
    IF days IS NULL THEN
        SELECT GREATEST(paid,COALESCE(MAX(current_period_end),paid)) INTO starts
          FROM plant_plan_subscriptions WHERE plant_id=plant AND status='ACTIVE';
        ends := ((starts AT TIME ZONE 'Asia/Kolkata') + make_interval(months => months)) AT TIME ZONE 'Asia/Kolkata';
        INSERT INTO plant_subscription_plans(plan_code,name,monthly_price,features,is_active)
        VALUES(o.sku,CASE o.sku WHEN 'ESSENTIAL_1M' THEN 'Essential Monthly'
            WHEN 'PROFESSIONAL_3M' THEN 'Professional Quarterly'
            WHEN 'BUSINESS_6M' THEN 'Business Plus' ELSE 'Enterprise 360 Annual' END,
            round(o.amount_minor::numeric/(100*months),2),'[]'::jsonb,TRUE)
        ON CONFLICT(plan_code) DO NOTHING;
        SELECT id INTO STRICT plan FROM plant_subscription_plans WHERE plan_code=o.sku;
        INSERT INTO plant_plan_subscriptions(plant_id,plan_id,status,current_period_start,current_period_end)
        VALUES(plant,plan,'ACTIVE',starts,ends) RETURNING id INTO sub;
    ELSE
        PERFORM record_verified_plant_promotion_cycle(plant,days,payment);
        SELECT GREATEST(paid,COALESCE(ends_at,paid)) INTO starts FROM plant_promotions
            WHERE plant_id=plant AND status NOT IN ('PAUSED','REVOKED') AND
            NOT (status='ACTIVE' AND ends_at IS NULL) FOR UPDATE;
        IF NOT FOUND THEN
            IF EXISTS(SELECT 1 FROM plant_promotions WHERE plant_id=plant) THEN
                RAISE EXCEPTION 'Promotion requires review' USING ERRCODE='23514';
            END IF;
            starts := paid;
        END IF;
        ends := starts + make_interval(days => days);
        INSERT INTO plant_promotions(plant_id,radius_km,status,starts_at,ends_at,audit_reason)
        VALUES(plant,30,'ACTIVE',paid,ends,'Verified commercial payment')
        ON CONFLICT(plant_id) DO UPDATE SET ends_at=EXCLUDED.ends_at,status='ACTIVE',
            starts_at=CASE WHEN plant_promotions.status='ACTIVE' AND plant_promotions.ends_at>paid
                THEN plant_promotions.starts_at ELSE paid END,
            audit_reason='Verified commercial payment',updated_at=paid
        RETURNING id INTO promo;
    END IF;
    INSERT INTO commercial_live_entitlements(order_id,plant_id,payment_id,subscription_id,promotion_id,starts_at,ends_at,sku)
        VALUES(o.id,plant,payment,sub,promo,starts,ends,o.sku);
    UPDATE commercial_live_orders SET status='VERIFIED',provider_payment_id=payment_ref,verified_at=paid,
        next_reconcile_at=paid+INTERVAL '1 hour' WHERE id=o.id;
    fiscal := EXTRACT(YEAR FROM (paid AT TIME ZONE 'Asia/Kolkata') - INTERVAL '3 months')::integer;
    INSERT INTO commercial_invoice_sequences(fiscal_year,last_number) VALUES(fiscal,1)
    ON CONFLICT(fiscal_year) DO UPDATE SET last_number=commercial_invoice_sequences.last_number+1
    RETURNING last_number INTO seq;
    invoice := 'TMR-'||right(fiscal::text,2)||'-'||lpad(seq::text,8,'0');
    snapshot := jsonb_build_object('document_type','COMMERCIAL_INVOICE','invoice_number',invoice,
        'issued_at',paid,'seller_name',o.seller_name,'seller_address',o.seller_address,
        'buyer_name',o.billing_name,'buyer_address',o.billing_address,'buyer_email',o.billing_email,
        'sku',o.sku,'currency','INR','subtotal_minor',o.amount_minor,'gst_minor',0,'total_minor',o.amount_minor,
        'tax_mode',o.tax_mode,'payment_id',payment_ref,'gateway_order_id',o.gateway_order_id,
        'starts_at',starts,'ends_at',ends,'catalog_version',o.catalog_version,'terms_version',o.terms_version);
    INSERT INTO commercial_live_invoices(order_id,invoice_number,issued_at,snapshot)
        VALUES(o.id,invoice,paid,snapshot);
    INSERT INTO commercial_live_outbox(event_key,plant_id,order_id,recipient_user,recipient,subject,body)
    VALUES('invoice/'||o.id,plant,o.id,o.payer_id,o.billing_email,
        'TrackMyRMC payment confirmed - '||invoice,
        'Payment verified. Commercial invoice '||invoice||E'\nSeller: '||o.seller_name||E'\n'||o.seller_address||
        E'\nBuyer: '||o.billing_name||E'\n'||o.billing_address||E'\nPackage: '||o.sku||
        E'\nPaid INR: '||to_char(o.amount_minor::numeric/100,'FM999999990.00')||E'\nGST not collected. Not a GST tax invoice.'||
        E'\nPayment reference: '||payment_ref||E'\nService period: '||(starts AT TIME ZONE 'Asia/Kolkata')::text||
        ' IST to '||(ends AT TIME ZONE 'Asia/Kolkata')::text||E' IST\nSupport: +91 74982 86760 / support@trackmyrmc.com');
    INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
        VALUES(o.payer_id,'commercial.payment.verified','commercial_order',o.id::text,
        jsonb_build_object('plant_id',plant,'invoice',invoice,'amount_minor',o.amount_minor,'sku',o.sku));
    RETURN o.id;
END;
$$; AND o.session_id ~ '^order_[A-Za-z0-9]{1,80} OR NOT EXISTS(
        SELECT 1 FROM plant_listing_requests WHERE plant_id=plant AND status='APPROVED') THEN
        RAISE EXCEPTION 'Invalid verified payment or plant approval' USING ERRCODE='23514';
    END IF;
    days := CASE o.sku WHEN 'PROMOTION_7D' THEN 7 WHEN 'PROMOTION_15D' THEN 15 WHEN 'PROMOTION_30D' THEN 30 END;
    months := CASE o.sku WHEN 'ESSENTIAL_1M' THEN 1 WHEN 'PROFESSIONAL_3M' THEN 3
        WHEN 'BUSINESS_6M' THEN 6 WHEN 'ENTERPRISE_12M' THEN 12 END;
    INSERT INTO plant_plan_payments(plant_id,order_number,amount,gateway_order_id,payment_status,paid_at)
        VALUES(plant,o.gateway_order_id,o.amount_minor::numeric/100,o.gateway_order_id,'PAID',paid)
        RETURNING id INTO payment;
    IF days IS NULL THEN
        SELECT GREATEST(paid,COALESCE(MAX(current_period_end),paid)) INTO starts
          FROM plant_plan_subscriptions WHERE plant_id=plant AND status='ACTIVE';
        ends := ((starts AT TIME ZONE 'Asia/Kolkata') + make_interval(months => months)) AT TIME ZONE 'Asia/Kolkata';
        INSERT INTO plant_subscription_plans(plan_code,name,monthly_price,features,is_active)
        VALUES(o.sku,CASE o.sku WHEN 'ESSENTIAL_1M' THEN 'Essential Monthly'
            WHEN 'PROFESSIONAL_3M' THEN 'Professional Quarterly'
            WHEN 'BUSINESS_6M' THEN 'Business Plus' ELSE 'Enterprise 360 Annual' END,
            round(o.amount_minor::numeric/(100*months),2),'[]'::jsonb,TRUE)
        ON CONFLICT(plan_code) DO NOTHING;
        SELECT id INTO STRICT plan FROM plant_subscription_plans WHERE plan_code=o.sku;
        INSERT INTO plant_plan_subscriptions(plant_id,plan_id,status,current_period_start,current_period_end)
        VALUES(plant,plan,'ACTIVE',starts,ends) RETURNING id INTO sub;
    ELSE
        PERFORM record_verified_plant_promotion_cycle(plant,days,payment);
        SELECT GREATEST(paid,COALESCE(ends_at,paid)) INTO starts FROM plant_promotions
            WHERE plant_id=plant AND status NOT IN ('PAUSED','REVOKED') AND
            NOT (status='ACTIVE' AND ends_at IS NULL) FOR UPDATE;
        IF NOT FOUND THEN
            IF EXISTS(SELECT 1 FROM plant_promotions WHERE plant_id=plant) THEN
                RAISE EXCEPTION 'Promotion requires review' USING ERRCODE='23514';
            END IF;
            starts := paid;
        END IF;
        ends := starts + make_interval(days => days);
        INSERT INTO plant_promotions(plant_id,radius_km,status,starts_at,ends_at,audit_reason)
        VALUES(plant,30,'ACTIVE',paid,ends,'Verified commercial payment')
        ON CONFLICT(plant_id) DO UPDATE SET ends_at=EXCLUDED.ends_at,status='ACTIVE',
            starts_at=CASE WHEN plant_promotions.status='ACTIVE' AND plant_promotions.ends_at>paid
                THEN plant_promotions.starts_at ELSE paid END,
            audit_reason='Verified commercial payment',updated_at=paid
        RETURNING id INTO promo;
    END IF;
    INSERT INTO commercial_live_entitlements(order_id,plant_id,payment_id,subscription_id,promotion_id,starts_at,ends_at,sku)
        VALUES(o.id,plant,payment,sub,promo,starts,ends,o.sku);
    UPDATE commercial_live_orders SET status='VERIFIED',provider_payment_id=payment_ref,verified_at=paid,
        next_reconcile_at=paid+INTERVAL '1 hour' WHERE id=o.id;
    fiscal := EXTRACT(YEAR FROM (paid AT TIME ZONE 'Asia/Kolkata') - INTERVAL '3 months')::integer;
    INSERT INTO commercial_invoice_sequences(fiscal_year,last_number) VALUES(fiscal,1)
    ON CONFLICT(fiscal_year) DO UPDATE SET last_number=commercial_invoice_sequences.last_number+1
    RETURNING last_number INTO seq;
    invoice := 'TMR-'||right(fiscal::text,2)||'-'||lpad(seq::text,8,'0');
    snapshot := jsonb_build_object('document_type','COMMERCIAL_INVOICE','invoice_number',invoice,
        'issued_at',paid,'seller_name',o.seller_name,'seller_address',o.seller_address,
        'buyer_name',o.billing_name,'buyer_address',o.billing_address,'buyer_email',o.billing_email,
        'sku',o.sku,'currency','INR','subtotal_minor',o.amount_minor,'gst_minor',0,'total_minor',o.amount_minor,
        'tax_mode',o.tax_mode,'payment_id',payment_ref,'gateway_order_id',o.gateway_order_id,
        'starts_at',starts,'ends_at',ends,'catalog_version',o.catalog_version,'terms_version',o.terms_version);
    INSERT INTO commercial_live_invoices(order_id,invoice_number,issued_at,snapshot)
        VALUES(o.id,invoice,paid,snapshot);
    INSERT INTO commercial_live_outbox(event_key,plant_id,order_id,recipient_user,recipient,subject,body)
    VALUES('invoice/'||o.id,plant,o.id,o.payer_id,o.billing_email,
        'TrackMyRMC payment confirmed - '||invoice,
        'Payment verified. Commercial invoice '||invoice||E'\nSeller: '||o.seller_name||E'\n'||o.seller_address||
        E'\nBuyer: '||o.billing_name||E'\n'||o.billing_address||E'\nPackage: '||o.sku||
        E'\nPaid INR: '||to_char(o.amount_minor::numeric/100,'FM999999990.00')||E'\nGST not collected. Not a GST tax invoice.'||
        E'\nPayment reference: '||payment_ref||E'\nService period: '||(starts AT TIME ZONE 'Asia/Kolkata')::text||
        ' IST to '||(ends AT TIME ZONE 'Asia/Kolkata')::text||E' IST\nSupport: +91 74982 86760 / support@trackmyrmc.com');
    INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
        VALUES(o.payer_id,'commercial.payment.verified','commercial_order',o.id::text,
        jsonb_build_object('plant_id',plant,'invoice',invoice,'amount_minor',o.amount_minor,'sku',o.sku));
    RETURN o.id;
END;
$$;)
        OR (o.gateway_order_id !~ '^rz[lr]_[0-9a-f]{32} OR NOT EXISTS(
        SELECT 1 FROM plant_listing_requests WHERE plant_id=plant AND status='APPROVED') THEN
        RAISE EXCEPTION 'Invalid verified payment or plant approval' USING ERRCODE='23514';
    END IF;
    days := CASE o.sku WHEN 'PROMOTION_7D' THEN 7 WHEN 'PROMOTION_15D' THEN 15 WHEN 'PROMOTION_30D' THEN 30 END;
    months := CASE o.sku WHEN 'ESSENTIAL_1M' THEN 1 WHEN 'PROFESSIONAL_3M' THEN 3
        WHEN 'BUSINESS_6M' THEN 6 WHEN 'ENTERPRISE_12M' THEN 12 END;
    INSERT INTO plant_plan_payments(plant_id,order_number,amount,gateway_order_id,payment_status,paid_at)
        VALUES(plant,o.gateway_order_id,o.amount_minor::numeric/100,o.gateway_order_id,'PAID',paid)
        RETURNING id INTO payment;
    IF days IS NULL THEN
        SELECT GREATEST(paid,COALESCE(MAX(current_period_end),paid)) INTO starts
          FROM plant_plan_subscriptions WHERE plant_id=plant AND status='ACTIVE';
        ends := ((starts AT TIME ZONE 'Asia/Kolkata') + make_interval(months => months)) AT TIME ZONE 'Asia/Kolkata';
        INSERT INTO plant_subscription_plans(plan_code,name,monthly_price,features,is_active)
        VALUES(o.sku,CASE o.sku WHEN 'ESSENTIAL_1M' THEN 'Essential Monthly'
            WHEN 'PROFESSIONAL_3M' THEN 'Professional Quarterly'
            WHEN 'BUSINESS_6M' THEN 'Business Plus' ELSE 'Enterprise 360 Annual' END,
            round(o.amount_minor::numeric/(100*months),2),'[]'::jsonb,TRUE)
        ON CONFLICT(plan_code) DO NOTHING;
        SELECT id INTO STRICT plan FROM plant_subscription_plans WHERE plan_code=o.sku;
        INSERT INTO plant_plan_subscriptions(plant_id,plan_id,status,current_period_start,current_period_end)
        VALUES(plant,plan,'ACTIVE',starts,ends) RETURNING id INTO sub;
    ELSE
        PERFORM record_verified_plant_promotion_cycle(plant,days,payment);
        SELECT GREATEST(paid,COALESCE(ends_at,paid)) INTO starts FROM plant_promotions
            WHERE plant_id=plant AND status NOT IN ('PAUSED','REVOKED') AND
            NOT (status='ACTIVE' AND ends_at IS NULL) FOR UPDATE;
        IF NOT FOUND THEN
            IF EXISTS(SELECT 1 FROM plant_promotions WHERE plant_id=plant) THEN
                RAISE EXCEPTION 'Promotion requires review' USING ERRCODE='23514';
            END IF;
            starts := paid;
        END IF;
        ends := starts + make_interval(days => days);
        INSERT INTO plant_promotions(plant_id,radius_km,status,starts_at,ends_at,audit_reason)
        VALUES(plant,30,'ACTIVE',paid,ends,'Verified commercial payment')
        ON CONFLICT(plant_id) DO UPDATE SET ends_at=EXCLUDED.ends_at,status='ACTIVE',
            starts_at=CASE WHEN plant_promotions.status='ACTIVE' AND plant_promotions.ends_at>paid
                THEN plant_promotions.starts_at ELSE paid END,
            audit_reason='Verified commercial payment',updated_at=paid
        RETURNING id INTO promo;
    END IF;
    INSERT INTO commercial_live_entitlements(order_id,plant_id,payment_id,subscription_id,promotion_id,starts_at,ends_at,sku)
        VALUES(o.id,plant,payment,sub,promo,starts,ends,o.sku);
    UPDATE commercial_live_orders SET status='VERIFIED',provider_payment_id=payment_ref,verified_at=paid,
        next_reconcile_at=paid+INTERVAL '1 hour' WHERE id=o.id;
    fiscal := EXTRACT(YEAR FROM (paid AT TIME ZONE 'Asia/Kolkata') - INTERVAL '3 months')::integer;
    INSERT INTO commercial_invoice_sequences(fiscal_year,last_number) VALUES(fiscal,1)
    ON CONFLICT(fiscal_year) DO UPDATE SET last_number=commercial_invoice_sequences.last_number+1
    RETURNING last_number INTO seq;
    invoice := 'TMR-'||right(fiscal::text,2)||'-'||lpad(seq::text,8,'0');
    snapshot := jsonb_build_object('document_type','COMMERCIAL_INVOICE','invoice_number',invoice,
        'issued_at',paid,'seller_name',o.seller_name,'seller_address',o.seller_address,
        'buyer_name',o.billing_name,'buyer_address',o.billing_address,'buyer_email',o.billing_email,
        'sku',o.sku,'currency','INR','subtotal_minor',o.amount_minor,'gst_minor',0,'total_minor',o.amount_minor,
        'tax_mode',o.tax_mode,'payment_id',payment_ref,'gateway_order_id',o.gateway_order_id,
        'starts_at',starts,'ends_at',ends,'catalog_version',o.catalog_version,'terms_version',o.terms_version);
    INSERT INTO commercial_live_invoices(order_id,invoice_number,issued_at,snapshot)
        VALUES(o.id,invoice,paid,snapshot);
    INSERT INTO commercial_live_outbox(event_key,plant_id,order_id,recipient_user,recipient,subject,body)
    VALUES('invoice/'||o.id,plant,o.id,o.payer_id,o.billing_email,
        'TrackMyRMC payment confirmed - '||invoice,
        'Payment verified. Commercial invoice '||invoice||E'\nSeller: '||o.seller_name||E'\n'||o.seller_address||
        E'\nBuyer: '||o.billing_name||E'\n'||o.billing_address||E'\nPackage: '||o.sku||
        E'\nPaid INR: '||to_char(o.amount_minor::numeric/100,'FM999999990.00')||E'\nGST not collected. Not a GST tax invoice.'||
        E'\nPayment reference: '||payment_ref||E'\nService period: '||(starts AT TIME ZONE 'Asia/Kolkata')::text||
        ' IST to '||(ends AT TIME ZONE 'Asia/Kolkata')::text||E' IST\nSupport: +91 74982 86760 / support@trackmyrmc.com');
    INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
        VALUES(o.payer_id,'commercial.payment.verified','commercial_order',o.id::text,
        jsonb_build_object('plant_id',plant,'invoice',invoice,'amount_minor',o.amount_minor,'sku',o.sku));
    RETURN o.id;
END;
$$; AND payment_ref ~ '^[0-9]{1,100} OR NOT EXISTS(
        SELECT 1 FROM plant_listing_requests WHERE plant_id=plant AND status='APPROVED') THEN
        RAISE EXCEPTION 'Invalid verified payment or plant approval' USING ERRCODE='23514';
    END IF;
    days := CASE o.sku WHEN 'PROMOTION_7D' THEN 7 WHEN 'PROMOTION_15D' THEN 15 WHEN 'PROMOTION_30D' THEN 30 END;
    months := CASE o.sku WHEN 'ESSENTIAL_1M' THEN 1 WHEN 'PROFESSIONAL_3M' THEN 3
        WHEN 'BUSINESS_6M' THEN 6 WHEN 'ENTERPRISE_12M' THEN 12 END;
    INSERT INTO plant_plan_payments(plant_id,order_number,amount,gateway_order_id,payment_status,paid_at)
        VALUES(plant,o.gateway_order_id,o.amount_minor::numeric/100,o.gateway_order_id,'PAID',paid)
        RETURNING id INTO payment;
    IF days IS NULL THEN
        SELECT GREATEST(paid,COALESCE(MAX(current_period_end),paid)) INTO starts
          FROM plant_plan_subscriptions WHERE plant_id=plant AND status='ACTIVE';
        ends := ((starts AT TIME ZONE 'Asia/Kolkata') + make_interval(months => months)) AT TIME ZONE 'Asia/Kolkata';
        INSERT INTO plant_subscription_plans(plan_code,name,monthly_price,features,is_active)
        VALUES(o.sku,CASE o.sku WHEN 'ESSENTIAL_1M' THEN 'Essential Monthly'
            WHEN 'PROFESSIONAL_3M' THEN 'Professional Quarterly'
            WHEN 'BUSINESS_6M' THEN 'Business Plus' ELSE 'Enterprise 360 Annual' END,
            round(o.amount_minor::numeric/(100*months),2),'[]'::jsonb,TRUE)
        ON CONFLICT(plan_code) DO NOTHING;
        SELECT id INTO STRICT plan FROM plant_subscription_plans WHERE plan_code=o.sku;
        INSERT INTO plant_plan_subscriptions(plant_id,plan_id,status,current_period_start,current_period_end)
        VALUES(plant,plan,'ACTIVE',starts,ends) RETURNING id INTO sub;
    ELSE
        PERFORM record_verified_plant_promotion_cycle(plant,days,payment);
        SELECT GREATEST(paid,COALESCE(ends_at,paid)) INTO starts FROM plant_promotions
            WHERE plant_id=plant AND status NOT IN ('PAUSED','REVOKED') AND
            NOT (status='ACTIVE' AND ends_at IS NULL) FOR UPDATE;
        IF NOT FOUND THEN
            IF EXISTS(SELECT 1 FROM plant_promotions WHERE plant_id=plant) THEN
                RAISE EXCEPTION 'Promotion requires review' USING ERRCODE='23514';
            END IF;
            starts := paid;
        END IF;
        ends := starts + make_interval(days => days);
        INSERT INTO plant_promotions(plant_id,radius_km,status,starts_at,ends_at,audit_reason)
        VALUES(plant,30,'ACTIVE',paid,ends,'Verified commercial payment')
        ON CONFLICT(plant_id) DO UPDATE SET ends_at=EXCLUDED.ends_at,status='ACTIVE',
            starts_at=CASE WHEN plant_promotions.status='ACTIVE' AND plant_promotions.ends_at>paid
                THEN plant_promotions.starts_at ELSE paid END,
            audit_reason='Verified commercial payment',updated_at=paid
        RETURNING id INTO promo;
    END IF;
    INSERT INTO commercial_live_entitlements(order_id,plant_id,payment_id,subscription_id,promotion_id,starts_at,ends_at,sku)
        VALUES(o.id,plant,payment,sub,promo,starts,ends,o.sku);
    UPDATE commercial_live_orders SET status='VERIFIED',provider_payment_id=payment_ref,verified_at=paid,
        next_reconcile_at=paid+INTERVAL '1 hour' WHERE id=o.id;
    fiscal := EXTRACT(YEAR FROM (paid AT TIME ZONE 'Asia/Kolkata') - INTERVAL '3 months')::integer;
    INSERT INTO commercial_invoice_sequences(fiscal_year,last_number) VALUES(fiscal,1)
    ON CONFLICT(fiscal_year) DO UPDATE SET last_number=commercial_invoice_sequences.last_number+1
    RETURNING last_number INTO seq;
    invoice := 'TMR-'||right(fiscal::text,2)||'-'||lpad(seq::text,8,'0');
    snapshot := jsonb_build_object('document_type','COMMERCIAL_INVOICE','invoice_number',invoice,
        'issued_at',paid,'seller_name',o.seller_name,'seller_address',o.seller_address,
        'buyer_name',o.billing_name,'buyer_address',o.billing_address,'buyer_email',o.billing_email,
        'sku',o.sku,'currency','INR','subtotal_minor',o.amount_minor,'gst_minor',0,'total_minor',o.amount_minor,
        'tax_mode',o.tax_mode,'payment_id',payment_ref,'gateway_order_id',o.gateway_order_id,
        'starts_at',starts,'ends_at',ends,'catalog_version',o.catalog_version,'terms_version',o.terms_version);
    INSERT INTO commercial_live_invoices(order_id,invoice_number,issued_at,snapshot)
        VALUES(o.id,invoice,paid,snapshot);
    INSERT INTO commercial_live_outbox(event_key,plant_id,order_id,recipient_user,recipient,subject,body)
    VALUES('invoice/'||o.id,plant,o.id,o.payer_id,o.billing_email,
        'TrackMyRMC payment confirmed - '||invoice,
        'Payment verified. Commercial invoice '||invoice||E'\nSeller: '||o.seller_name||E'\n'||o.seller_address||
        E'\nBuyer: '||o.billing_name||E'\n'||o.billing_address||E'\nPackage: '||o.sku||
        E'\nPaid INR: '||to_char(o.amount_minor::numeric/100,'FM999999990.00')||E'\nGST not collected. Not a GST tax invoice.'||
        E'\nPayment reference: '||payment_ref||E'\nService period: '||(starts AT TIME ZONE 'Asia/Kolkata')::text||
        ' IST to '||(ends AT TIME ZONE 'Asia/Kolkata')::text||E' IST\nSupport: +91 74982 86760 / support@trackmyrmc.com');
    INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
        VALUES(o.payer_id,'commercial.payment.verified','commercial_order',o.id::text,
        jsonb_build_object('plant_id',plant,'invoice',invoice,'amount_minor',o.amount_minor,'sku',o.sku));
    RETURN o.id;
END;
$$;)
    ) OR NOT EXISTS(
        SELECT 1 FROM plant_listing_requests WHERE plant_id=plant AND status='APPROVED') THEN
        RAISE EXCEPTION 'Invalid verified payment or plant approval' USING ERRCODE='23514';
    END IF;
    days := CASE o.sku WHEN 'PROMOTION_7D' THEN 7 WHEN 'PROMOTION_15D' THEN 15 WHEN 'PROMOTION_30D' THEN 30 END;
    months := CASE o.sku WHEN 'ESSENTIAL_1M' THEN 1 WHEN 'PROFESSIONAL_3M' THEN 3
        WHEN 'BUSINESS_6M' THEN 6 WHEN 'ENTERPRISE_12M' THEN 12 END;
    INSERT INTO plant_plan_payments(plant_id,order_number,amount,gateway_order_id,payment_status,paid_at)
        VALUES(plant,o.gateway_order_id,o.amount_minor::numeric/100,o.gateway_order_id,'PAID',paid)
        RETURNING id INTO payment;
    IF days IS NULL THEN
        SELECT GREATEST(paid,COALESCE(MAX(current_period_end),paid)) INTO starts
          FROM plant_plan_subscriptions WHERE plant_id=plant AND status='ACTIVE';
        ends := ((starts AT TIME ZONE 'Asia/Kolkata') + make_interval(months => months)) AT TIME ZONE 'Asia/Kolkata';
        INSERT INTO plant_subscription_plans(plan_code,name,monthly_price,features,is_active)
        VALUES(o.sku,CASE o.sku WHEN 'ESSENTIAL_1M' THEN 'Essential Monthly'
            WHEN 'PROFESSIONAL_3M' THEN 'Professional Quarterly'
            WHEN 'BUSINESS_6M' THEN 'Business Plus' ELSE 'Enterprise 360 Annual' END,
            round(o.amount_minor::numeric/(100*months),2),'[]'::jsonb,TRUE)
        ON CONFLICT(plan_code) DO NOTHING;
        SELECT id INTO STRICT plan FROM plant_subscription_plans WHERE plan_code=o.sku;
        INSERT INTO plant_plan_subscriptions(plant_id,plan_id,status,current_period_start,current_period_end)
        VALUES(plant,plan,'ACTIVE',starts,ends) RETURNING id INTO sub;
    ELSE
        PERFORM record_verified_plant_promotion_cycle(plant,days,payment);
        SELECT GREATEST(paid,COALESCE(ends_at,paid)) INTO starts FROM plant_promotions
            WHERE plant_id=plant AND status NOT IN ('PAUSED','REVOKED') AND
            NOT (status='ACTIVE' AND ends_at IS NULL) FOR UPDATE;
        IF NOT FOUND THEN
            IF EXISTS(SELECT 1 FROM plant_promotions WHERE plant_id=plant) THEN
                RAISE EXCEPTION 'Promotion requires review' USING ERRCODE='23514';
            END IF;
            starts := paid;
        END IF;
        ends := starts + make_interval(days => days);
        INSERT INTO plant_promotions(plant_id,radius_km,status,starts_at,ends_at,audit_reason)
        VALUES(plant,30,'ACTIVE',paid,ends,'Verified commercial payment')
        ON CONFLICT(plant_id) DO UPDATE SET ends_at=EXCLUDED.ends_at,status='ACTIVE',
            starts_at=CASE WHEN plant_promotions.status='ACTIVE' AND plant_promotions.ends_at>paid
                THEN plant_promotions.starts_at ELSE paid END,
            audit_reason='Verified commercial payment',updated_at=paid
        RETURNING id INTO promo;
    END IF;
    INSERT INTO commercial_live_entitlements(order_id,plant_id,payment_id,subscription_id,promotion_id,starts_at,ends_at,sku)
        VALUES(o.id,plant,payment,sub,promo,starts,ends,o.sku);
    UPDATE commercial_live_orders SET status='VERIFIED',provider_payment_id=payment_ref,verified_at=paid,
        next_reconcile_at=paid+INTERVAL '1 hour' WHERE id=o.id;
    fiscal := EXTRACT(YEAR FROM (paid AT TIME ZONE 'Asia/Kolkata') - INTERVAL '3 months')::integer;
    INSERT INTO commercial_invoice_sequences(fiscal_year,last_number) VALUES(fiscal,1)
    ON CONFLICT(fiscal_year) DO UPDATE SET last_number=commercial_invoice_sequences.last_number+1
    RETURNING last_number INTO seq;
    invoice := 'TMR-'||right(fiscal::text,2)||'-'||lpad(seq::text,8,'0');
    snapshot := jsonb_build_object('document_type','COMMERCIAL_INVOICE','invoice_number',invoice,
        'issued_at',paid,'seller_name',o.seller_name,'seller_address',o.seller_address,
        'buyer_name',o.billing_name,'buyer_address',o.billing_address,'buyer_email',o.billing_email,
        'sku',o.sku,'currency','INR','subtotal_minor',o.amount_minor,'gst_minor',0,'total_minor',o.amount_minor,
        'tax_mode',o.tax_mode,'payment_id',payment_ref,'gateway_order_id',o.gateway_order_id,
        'starts_at',starts,'ends_at',ends,'catalog_version',o.catalog_version,'terms_version',o.terms_version);
    INSERT INTO commercial_live_invoices(order_id,invoice_number,issued_at,snapshot)
        VALUES(o.id,invoice,paid,snapshot);
    INSERT INTO commercial_live_outbox(event_key,plant_id,order_id,recipient_user,recipient,subject,body)
    VALUES('invoice/'||o.id,plant,o.id,o.payer_id,o.billing_email,
        'TrackMyRMC payment confirmed - '||invoice,
        'Payment verified. Commercial invoice '||invoice||E'\nSeller: '||o.seller_name||E'\n'||o.seller_address||
        E'\nBuyer: '||o.billing_name||E'\n'||o.billing_address||E'\nPackage: '||o.sku||
        E'\nPaid INR: '||to_char(o.amount_minor::numeric/100,'FM999999990.00')||E'\nGST not collected. Not a GST tax invoice.'||
        E'\nPayment reference: '||payment_ref||E'\nService period: '||(starts AT TIME ZONE 'Asia/Kolkata')::text||
        ' IST to '||(ends AT TIME ZONE 'Asia/Kolkata')::text||E' IST\nSupport: +91 74982 86760 / support@trackmyrmc.com');
    INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
        VALUES(o.payer_id,'commercial.payment.verified','commercial_order',o.id::text,
        jsonb_build_object('plant_id',plant,'invoice',invoice,'amount_minor',o.amount_minor,'sku',o.sku));
    RETURN o.id;
END;
$$; THEN 'razorpay' ELSE 'cashfree' END,
        'provider_order_id',CASE WHEN o.gateway_order_id ~ '^rz[lr]_[0-9a-f]{32}
        'starts_at',starts,'ends_at',ends,'catalog_version',o.catalog_version,'terms_version',o.terms_version);
    INSERT INTO commercial_live_invoices(order_id,invoice_number,issued_at,snapshot)
        VALUES(o.id,invoice,paid,snapshot);
    INSERT INTO commercial_live_outbox(event_key,plant_id,order_id,recipient_user,recipient,subject,body)
    VALUES('invoice/'||o.id,plant,o.id,o.payer_id,o.billing_email,
        'TrackMyRMC payment confirmed - '||invoice,
        'Payment verified. Commercial invoice '||invoice||E'\nSeller: '||o.seller_name||E'\n'||o.seller_address||
        E'\nBuyer: '||o.billing_name||E'\n'||o.billing_address||E'\nPackage: '||o.sku||
        E'\nPaid INR: '||to_char(o.amount_minor::numeric/100,'FM999999990.00')||E'\nGST not collected. Not a GST tax invoice.'||
        E'\nPayment reference: '||payment_ref||E'\nService period: '||(starts AT TIME ZONE 'Asia/Kolkata')::text||
        ' IST to '||(ends AT TIME ZONE 'Asia/Kolkata')::text||E' IST\nSupport: +91 74982 86760 / support@trackmyrmc.com');
    INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
        VALUES(o.payer_id,'commercial.payment.verified','commercial_order',o.id::text,
        jsonb_build_object('plant_id',plant,'invoice',invoice,'amount_minor',o.amount_minor,'sku',o.sku));
    RETURN o.id;
END;
$$; AND payment_ref ~ '^pay_[A-Za-z0-9]{1,80} OR NOT EXISTS(
        SELECT 1 FROM plant_listing_requests WHERE plant_id=plant AND status='APPROVED') THEN
        RAISE EXCEPTION 'Invalid verified payment or plant approval' USING ERRCODE='23514';
    END IF;
    days := CASE o.sku WHEN 'PROMOTION_7D' THEN 7 WHEN 'PROMOTION_15D' THEN 15 WHEN 'PROMOTION_30D' THEN 30 END;
    months := CASE o.sku WHEN 'ESSENTIAL_1M' THEN 1 WHEN 'PROFESSIONAL_3M' THEN 3
        WHEN 'BUSINESS_6M' THEN 6 WHEN 'ENTERPRISE_12M' THEN 12 END;
    INSERT INTO plant_plan_payments(plant_id,order_number,amount,gateway_order_id,payment_status,paid_at)
        VALUES(plant,o.gateway_order_id,o.amount_minor::numeric/100,o.gateway_order_id,'PAID',paid)
        RETURNING id INTO payment;
    IF days IS NULL THEN
        SELECT GREATEST(paid,COALESCE(MAX(current_period_end),paid)) INTO starts
          FROM plant_plan_subscriptions WHERE plant_id=plant AND status='ACTIVE';
        ends := ((starts AT TIME ZONE 'Asia/Kolkata') + make_interval(months => months)) AT TIME ZONE 'Asia/Kolkata';
        INSERT INTO plant_subscription_plans(plan_code,name,monthly_price,features,is_active)
        VALUES(o.sku,CASE o.sku WHEN 'ESSENTIAL_1M' THEN 'Essential Monthly'
            WHEN 'PROFESSIONAL_3M' THEN 'Professional Quarterly'
            WHEN 'BUSINESS_6M' THEN 'Business Plus' ELSE 'Enterprise 360 Annual' END,
            round(o.amount_minor::numeric/(100*months),2),'[]'::jsonb,TRUE)
        ON CONFLICT(plan_code) DO NOTHING;
        SELECT id INTO STRICT plan FROM plant_subscription_plans WHERE plan_code=o.sku;
        INSERT INTO plant_plan_subscriptions(plant_id,plan_id,status,current_period_start,current_period_end)
        VALUES(plant,plan,'ACTIVE',starts,ends) RETURNING id INTO sub;
    ELSE
        PERFORM record_verified_plant_promotion_cycle(plant,days,payment);
        SELECT GREATEST(paid,COALESCE(ends_at,paid)) INTO starts FROM plant_promotions
            WHERE plant_id=plant AND status NOT IN ('PAUSED','REVOKED') AND
            NOT (status='ACTIVE' AND ends_at IS NULL) FOR UPDATE;
        IF NOT FOUND THEN
            IF EXISTS(SELECT 1 FROM plant_promotions WHERE plant_id=plant) THEN
                RAISE EXCEPTION 'Promotion requires review' USING ERRCODE='23514';
            END IF;
            starts := paid;
        END IF;
        ends := starts + make_interval(days => days);
        INSERT INTO plant_promotions(plant_id,radius_km,status,starts_at,ends_at,audit_reason)
        VALUES(plant,30,'ACTIVE',paid,ends,'Verified commercial payment')
        ON CONFLICT(plant_id) DO UPDATE SET ends_at=EXCLUDED.ends_at,status='ACTIVE',
            starts_at=CASE WHEN plant_promotions.status='ACTIVE' AND plant_promotions.ends_at>paid
                THEN plant_promotions.starts_at ELSE paid END,
            audit_reason='Verified commercial payment',updated_at=paid
        RETURNING id INTO promo;
    END IF;
    INSERT INTO commercial_live_entitlements(order_id,plant_id,payment_id,subscription_id,promotion_id,starts_at,ends_at,sku)
        VALUES(o.id,plant,payment,sub,promo,starts,ends,o.sku);
    UPDATE commercial_live_orders SET status='VERIFIED',provider_payment_id=payment_ref,verified_at=paid,
        next_reconcile_at=paid+INTERVAL '1 hour' WHERE id=o.id;
    fiscal := EXTRACT(YEAR FROM (paid AT TIME ZONE 'Asia/Kolkata') - INTERVAL '3 months')::integer;
    INSERT INTO commercial_invoice_sequences(fiscal_year,last_number) VALUES(fiscal,1)
    ON CONFLICT(fiscal_year) DO UPDATE SET last_number=commercial_invoice_sequences.last_number+1
    RETURNING last_number INTO seq;
    invoice := 'TMR-'||right(fiscal::text,2)||'-'||lpad(seq::text,8,'0');
    snapshot := jsonb_build_object('document_type','COMMERCIAL_INVOICE','invoice_number',invoice,
        'issued_at',paid,'seller_name',o.seller_name,'seller_address',o.seller_address,
        'buyer_name',o.billing_name,'buyer_address',o.billing_address,'buyer_email',o.billing_email,
        'sku',o.sku,'currency','INR','subtotal_minor',o.amount_minor,'gst_minor',0,'total_minor',o.amount_minor,
        'tax_mode',o.tax_mode,'payment_id',payment_ref,'gateway_order_id',o.gateway_order_id,
        'starts_at',starts,'ends_at',ends,'catalog_version',o.catalog_version,'terms_version',o.terms_version);
    INSERT INTO commercial_live_invoices(order_id,invoice_number,issued_at,snapshot)
        VALUES(o.id,invoice,paid,snapshot);
    INSERT INTO commercial_live_outbox(event_key,plant_id,order_id,recipient_user,recipient,subject,body)
    VALUES('invoice/'||o.id,plant,o.id,o.payer_id,o.billing_email,
        'TrackMyRMC payment confirmed - '||invoice,
        'Payment verified. Commercial invoice '||invoice||E'\nSeller: '||o.seller_name||E'\n'||o.seller_address||
        E'\nBuyer: '||o.billing_name||E'\n'||o.billing_address||E'\nPackage: '||o.sku||
        E'\nPaid INR: '||to_char(o.amount_minor::numeric/100,'FM999999990.00')||E'\nGST not collected. Not a GST tax invoice.'||
        E'\nPayment reference: '||payment_ref||E'\nService period: '||(starts AT TIME ZONE 'Asia/Kolkata')::text||
        ' IST to '||(ends AT TIME ZONE 'Asia/Kolkata')::text||E' IST\nSupport: +91 74982 86760 / support@trackmyrmc.com');
    INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
        VALUES(o.payer_id,'commercial.payment.verified','commercial_order',o.id::text,
        jsonb_build_object('plant_id',plant,'invoice',invoice,'amount_minor',o.amount_minor,'sku',o.sku));
    RETURN o.id;
END;
$$; AND o.session_id ~ '^order_[A-Za-z0-9]{1,80} OR NOT EXISTS(
        SELECT 1 FROM plant_listing_requests WHERE plant_id=plant AND status='APPROVED') THEN
        RAISE EXCEPTION 'Invalid verified payment or plant approval' USING ERRCODE='23514';
    END IF;
    days := CASE o.sku WHEN 'PROMOTION_7D' THEN 7 WHEN 'PROMOTION_15D' THEN 15 WHEN 'PROMOTION_30D' THEN 30 END;
    months := CASE o.sku WHEN 'ESSENTIAL_1M' THEN 1 WHEN 'PROFESSIONAL_3M' THEN 3
        WHEN 'BUSINESS_6M' THEN 6 WHEN 'ENTERPRISE_12M' THEN 12 END;
    INSERT INTO plant_plan_payments(plant_id,order_number,amount,gateway_order_id,payment_status,paid_at)
        VALUES(plant,o.gateway_order_id,o.amount_minor::numeric/100,o.gateway_order_id,'PAID',paid)
        RETURNING id INTO payment;
    IF days IS NULL THEN
        SELECT GREATEST(paid,COALESCE(MAX(current_period_end),paid)) INTO starts
          FROM plant_plan_subscriptions WHERE plant_id=plant AND status='ACTIVE';
        ends := ((starts AT TIME ZONE 'Asia/Kolkata') + make_interval(months => months)) AT TIME ZONE 'Asia/Kolkata';
        INSERT INTO plant_subscription_plans(plan_code,name,monthly_price,features,is_active)
        VALUES(o.sku,CASE o.sku WHEN 'ESSENTIAL_1M' THEN 'Essential Monthly'
            WHEN 'PROFESSIONAL_3M' THEN 'Professional Quarterly'
            WHEN 'BUSINESS_6M' THEN 'Business Plus' ELSE 'Enterprise 360 Annual' END,
            round(o.amount_minor::numeric/(100*months),2),'[]'::jsonb,TRUE)
        ON CONFLICT(plan_code) DO NOTHING;
        SELECT id INTO STRICT plan FROM plant_subscription_plans WHERE plan_code=o.sku;
        INSERT INTO plant_plan_subscriptions(plant_id,plan_id,status,current_period_start,current_period_end)
        VALUES(plant,plan,'ACTIVE',starts,ends) RETURNING id INTO sub;
    ELSE
        PERFORM record_verified_plant_promotion_cycle(plant,days,payment);
        SELECT GREATEST(paid,COALESCE(ends_at,paid)) INTO starts FROM plant_promotions
            WHERE plant_id=plant AND status NOT IN ('PAUSED','REVOKED') AND
            NOT (status='ACTIVE' AND ends_at IS NULL) FOR UPDATE;
        IF NOT FOUND THEN
            IF EXISTS(SELECT 1 FROM plant_promotions WHERE plant_id=plant) THEN
                RAISE EXCEPTION 'Promotion requires review' USING ERRCODE='23514';
            END IF;
            starts := paid;
        END IF;
        ends := starts + make_interval(days => days);
        INSERT INTO plant_promotions(plant_id,radius_km,status,starts_at,ends_at,audit_reason)
        VALUES(plant,30,'ACTIVE',paid,ends,'Verified commercial payment')
        ON CONFLICT(plant_id) DO UPDATE SET ends_at=EXCLUDED.ends_at,status='ACTIVE',
            starts_at=CASE WHEN plant_promotions.status='ACTIVE' AND plant_promotions.ends_at>paid
                THEN plant_promotions.starts_at ELSE paid END,
            audit_reason='Verified commercial payment',updated_at=paid
        RETURNING id INTO promo;
    END IF;
    INSERT INTO commercial_live_entitlements(order_id,plant_id,payment_id,subscription_id,promotion_id,starts_at,ends_at,sku)
        VALUES(o.id,plant,payment,sub,promo,starts,ends,o.sku);
    UPDATE commercial_live_orders SET status='VERIFIED',provider_payment_id=payment_ref,verified_at=paid,
        next_reconcile_at=paid+INTERVAL '1 hour' WHERE id=o.id;
    fiscal := EXTRACT(YEAR FROM (paid AT TIME ZONE 'Asia/Kolkata') - INTERVAL '3 months')::integer;
    INSERT INTO commercial_invoice_sequences(fiscal_year,last_number) VALUES(fiscal,1)
    ON CONFLICT(fiscal_year) DO UPDATE SET last_number=commercial_invoice_sequences.last_number+1
    RETURNING last_number INTO seq;
    invoice := 'TMR-'||right(fiscal::text,2)||'-'||lpad(seq::text,8,'0');
    snapshot := jsonb_build_object('document_type','COMMERCIAL_INVOICE','invoice_number',invoice,
        'issued_at',paid,'seller_name',o.seller_name,'seller_address',o.seller_address,
        'buyer_name',o.billing_name,'buyer_address',o.billing_address,'buyer_email',o.billing_email,
        'sku',o.sku,'currency','INR','subtotal_minor',o.amount_minor,'gst_minor',0,'total_minor',o.amount_minor,
        'tax_mode',o.tax_mode,'payment_id',payment_ref,'gateway_order_id',o.gateway_order_id,
        'starts_at',starts,'ends_at',ends,'catalog_version',o.catalog_version,'terms_version',o.terms_version);
    INSERT INTO commercial_live_invoices(order_id,invoice_number,issued_at,snapshot)
        VALUES(o.id,invoice,paid,snapshot);
    INSERT INTO commercial_live_outbox(event_key,plant_id,order_id,recipient_user,recipient,subject,body)
    VALUES('invoice/'||o.id,plant,o.id,o.payer_id,o.billing_email,
        'TrackMyRMC payment confirmed - '||invoice,
        'Payment verified. Commercial invoice '||invoice||E'\nSeller: '||o.seller_name||E'\n'||o.seller_address||
        E'\nBuyer: '||o.billing_name||E'\n'||o.billing_address||E'\nPackage: '||o.sku||
        E'\nPaid INR: '||to_char(o.amount_minor::numeric/100,'FM999999990.00')||E'\nGST not collected. Not a GST tax invoice.'||
        E'\nPayment reference: '||payment_ref||E'\nService period: '||(starts AT TIME ZONE 'Asia/Kolkata')::text||
        ' IST to '||(ends AT TIME ZONE 'Asia/Kolkata')::text||E' IST\nSupport: +91 74982 86760 / support@trackmyrmc.com');
    INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
        VALUES(o.payer_id,'commercial.payment.verified','commercial_order',o.id::text,
        jsonb_build_object('plant_id',plant,'invoice',invoice,'amount_minor',o.amount_minor,'sku',o.sku));
    RETURN o.id;
END;
$$;)
        OR (o.gateway_order_id !~ '^rz[lr]_[0-9a-f]{32} OR NOT EXISTS(
        SELECT 1 FROM plant_listing_requests WHERE plant_id=plant AND status='APPROVED') THEN
        RAISE EXCEPTION 'Invalid verified payment or plant approval' USING ERRCODE='23514';
    END IF;
    days := CASE o.sku WHEN 'PROMOTION_7D' THEN 7 WHEN 'PROMOTION_15D' THEN 15 WHEN 'PROMOTION_30D' THEN 30 END;
    months := CASE o.sku WHEN 'ESSENTIAL_1M' THEN 1 WHEN 'PROFESSIONAL_3M' THEN 3
        WHEN 'BUSINESS_6M' THEN 6 WHEN 'ENTERPRISE_12M' THEN 12 END;
    INSERT INTO plant_plan_payments(plant_id,order_number,amount,gateway_order_id,payment_status,paid_at)
        VALUES(plant,o.gateway_order_id,o.amount_minor::numeric/100,o.gateway_order_id,'PAID',paid)
        RETURNING id INTO payment;
    IF days IS NULL THEN
        SELECT GREATEST(paid,COALESCE(MAX(current_period_end),paid)) INTO starts
          FROM plant_plan_subscriptions WHERE plant_id=plant AND status='ACTIVE';
        ends := ((starts AT TIME ZONE 'Asia/Kolkata') + make_interval(months => months)) AT TIME ZONE 'Asia/Kolkata';
        INSERT INTO plant_subscription_plans(plan_code,name,monthly_price,features,is_active)
        VALUES(o.sku,CASE o.sku WHEN 'ESSENTIAL_1M' THEN 'Essential Monthly'
            WHEN 'PROFESSIONAL_3M' THEN 'Professional Quarterly'
            WHEN 'BUSINESS_6M' THEN 'Business Plus' ELSE 'Enterprise 360 Annual' END,
            round(o.amount_minor::numeric/(100*months),2),'[]'::jsonb,TRUE)
        ON CONFLICT(plan_code) DO NOTHING;
        SELECT id INTO STRICT plan FROM plant_subscription_plans WHERE plan_code=o.sku;
        INSERT INTO plant_plan_subscriptions(plant_id,plan_id,status,current_period_start,current_period_end)
        VALUES(plant,plan,'ACTIVE',starts,ends) RETURNING id INTO sub;
    ELSE
        PERFORM record_verified_plant_promotion_cycle(plant,days,payment);
        SELECT GREATEST(paid,COALESCE(ends_at,paid)) INTO starts FROM plant_promotions
            WHERE plant_id=plant AND status NOT IN ('PAUSED','REVOKED') AND
            NOT (status='ACTIVE' AND ends_at IS NULL) FOR UPDATE;
        IF NOT FOUND THEN
            IF EXISTS(SELECT 1 FROM plant_promotions WHERE plant_id=plant) THEN
                RAISE EXCEPTION 'Promotion requires review' USING ERRCODE='23514';
            END IF;
            starts := paid;
        END IF;
        ends := starts + make_interval(days => days);
        INSERT INTO plant_promotions(plant_id,radius_km,status,starts_at,ends_at,audit_reason)
        VALUES(plant,30,'ACTIVE',paid,ends,'Verified commercial payment')
        ON CONFLICT(plant_id) DO UPDATE SET ends_at=EXCLUDED.ends_at,status='ACTIVE',
            starts_at=CASE WHEN plant_promotions.status='ACTIVE' AND plant_promotions.ends_at>paid
                THEN plant_promotions.starts_at ELSE paid END,
            audit_reason='Verified commercial payment',updated_at=paid
        RETURNING id INTO promo;
    END IF;
    INSERT INTO commercial_live_entitlements(order_id,plant_id,payment_id,subscription_id,promotion_id,starts_at,ends_at,sku)
        VALUES(o.id,plant,payment,sub,promo,starts,ends,o.sku);
    UPDATE commercial_live_orders SET status='VERIFIED',provider_payment_id=payment_ref,verified_at=paid,
        next_reconcile_at=paid+INTERVAL '1 hour' WHERE id=o.id;
    fiscal := EXTRACT(YEAR FROM (paid AT TIME ZONE 'Asia/Kolkata') - INTERVAL '3 months')::integer;
    INSERT INTO commercial_invoice_sequences(fiscal_year,last_number) VALUES(fiscal,1)
    ON CONFLICT(fiscal_year) DO UPDATE SET last_number=commercial_invoice_sequences.last_number+1
    RETURNING last_number INTO seq;
    invoice := 'TMR-'||right(fiscal::text,2)||'-'||lpad(seq::text,8,'0');
    snapshot := jsonb_build_object('document_type','COMMERCIAL_INVOICE','invoice_number',invoice,
        'issued_at',paid,'seller_name',o.seller_name,'seller_address',o.seller_address,
        'buyer_name',o.billing_name,'buyer_address',o.billing_address,'buyer_email',o.billing_email,
        'sku',o.sku,'currency','INR','subtotal_minor',o.amount_minor,'gst_minor',0,'total_minor',o.amount_minor,
        'tax_mode',o.tax_mode,'payment_id',payment_ref,'gateway_order_id',o.gateway_order_id,
        'starts_at',starts,'ends_at',ends,'catalog_version',o.catalog_version,'terms_version',o.terms_version);
    INSERT INTO commercial_live_invoices(order_id,invoice_number,issued_at,snapshot)
        VALUES(o.id,invoice,paid,snapshot);
    INSERT INTO commercial_live_outbox(event_key,plant_id,order_id,recipient_user,recipient,subject,body)
    VALUES('invoice/'||o.id,plant,o.id,o.payer_id,o.billing_email,
        'TrackMyRMC payment confirmed - '||invoice,
        'Payment verified. Commercial invoice '||invoice||E'\nSeller: '||o.seller_name||E'\n'||o.seller_address||
        E'\nBuyer: '||o.billing_name||E'\n'||o.billing_address||E'\nPackage: '||o.sku||
        E'\nPaid INR: '||to_char(o.amount_minor::numeric/100,'FM999999990.00')||E'\nGST not collected. Not a GST tax invoice.'||
        E'\nPayment reference: '||payment_ref||E'\nService period: '||(starts AT TIME ZONE 'Asia/Kolkata')::text||
        ' IST to '||(ends AT TIME ZONE 'Asia/Kolkata')::text||E' IST\nSupport: +91 74982 86760 / support@trackmyrmc.com');
    INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
        VALUES(o.payer_id,'commercial.payment.verified','commercial_order',o.id::text,
        jsonb_build_object('plant_id',plant,'invoice',invoice,'amount_minor',o.amount_minor,'sku',o.sku));
    RETURN o.id;
END;
$$; AND payment_ref ~ '^[0-9]{1,100} OR NOT EXISTS(
        SELECT 1 FROM plant_listing_requests WHERE plant_id=plant AND status='APPROVED') THEN
        RAISE EXCEPTION 'Invalid verified payment or plant approval' USING ERRCODE='23514';
    END IF;
    days := CASE o.sku WHEN 'PROMOTION_7D' THEN 7 WHEN 'PROMOTION_15D' THEN 15 WHEN 'PROMOTION_30D' THEN 30 END;
    months := CASE o.sku WHEN 'ESSENTIAL_1M' THEN 1 WHEN 'PROFESSIONAL_3M' THEN 3
        WHEN 'BUSINESS_6M' THEN 6 WHEN 'ENTERPRISE_12M' THEN 12 END;
    INSERT INTO plant_plan_payments(plant_id,order_number,amount,gateway_order_id,payment_status,paid_at)
        VALUES(plant,o.gateway_order_id,o.amount_minor::numeric/100,o.gateway_order_id,'PAID',paid)
        RETURNING id INTO payment;
    IF days IS NULL THEN
        SELECT GREATEST(paid,COALESCE(MAX(current_period_end),paid)) INTO starts
          FROM plant_plan_subscriptions WHERE plant_id=plant AND status='ACTIVE';
        ends := ((starts AT TIME ZONE 'Asia/Kolkata') + make_interval(months => months)) AT TIME ZONE 'Asia/Kolkata';
        INSERT INTO plant_subscription_plans(plan_code,name,monthly_price,features,is_active)
        VALUES(o.sku,CASE o.sku WHEN 'ESSENTIAL_1M' THEN 'Essential Monthly'
            WHEN 'PROFESSIONAL_3M' THEN 'Professional Quarterly'
            WHEN 'BUSINESS_6M' THEN 'Business Plus' ELSE 'Enterprise 360 Annual' END,
            round(o.amount_minor::numeric/(100*months),2),'[]'::jsonb,TRUE)
        ON CONFLICT(plan_code) DO NOTHING;
        SELECT id INTO STRICT plan FROM plant_subscription_plans WHERE plan_code=o.sku;
        INSERT INTO plant_plan_subscriptions(plant_id,plan_id,status,current_period_start,current_period_end)
        VALUES(plant,plan,'ACTIVE',starts,ends) RETURNING id INTO sub;
    ELSE
        PERFORM record_verified_plant_promotion_cycle(plant,days,payment);
        SELECT GREATEST(paid,COALESCE(ends_at,paid)) INTO starts FROM plant_promotions
            WHERE plant_id=plant AND status NOT IN ('PAUSED','REVOKED') AND
            NOT (status='ACTIVE' AND ends_at IS NULL) FOR UPDATE;
        IF NOT FOUND THEN
            IF EXISTS(SELECT 1 FROM plant_promotions WHERE plant_id=plant) THEN
                RAISE EXCEPTION 'Promotion requires review' USING ERRCODE='23514';
            END IF;
            starts := paid;
        END IF;
        ends := starts + make_interval(days => days);
        INSERT INTO plant_promotions(plant_id,radius_km,status,starts_at,ends_at,audit_reason)
        VALUES(plant,30,'ACTIVE',paid,ends,'Verified commercial payment')
        ON CONFLICT(plant_id) DO UPDATE SET ends_at=EXCLUDED.ends_at,status='ACTIVE',
            starts_at=CASE WHEN plant_promotions.status='ACTIVE' AND plant_promotions.ends_at>paid
                THEN plant_promotions.starts_at ELSE paid END,
            audit_reason='Verified commercial payment',updated_at=paid
        RETURNING id INTO promo;
    END IF;
    INSERT INTO commercial_live_entitlements(order_id,plant_id,payment_id,subscription_id,promotion_id,starts_at,ends_at,sku)
        VALUES(o.id,plant,payment,sub,promo,starts,ends,o.sku);
    UPDATE commercial_live_orders SET status='VERIFIED',provider_payment_id=payment_ref,verified_at=paid,
        next_reconcile_at=paid+INTERVAL '1 hour' WHERE id=o.id;
    fiscal := EXTRACT(YEAR FROM (paid AT TIME ZONE 'Asia/Kolkata') - INTERVAL '3 months')::integer;
    INSERT INTO commercial_invoice_sequences(fiscal_year,last_number) VALUES(fiscal,1)
    ON CONFLICT(fiscal_year) DO UPDATE SET last_number=commercial_invoice_sequences.last_number+1
    RETURNING last_number INTO seq;
    invoice := 'TMR-'||right(fiscal::text,2)||'-'||lpad(seq::text,8,'0');
    snapshot := jsonb_build_object('document_type','COMMERCIAL_INVOICE','invoice_number',invoice,
        'issued_at',paid,'seller_name',o.seller_name,'seller_address',o.seller_address,
        'buyer_name',o.billing_name,'buyer_address',o.billing_address,'buyer_email',o.billing_email,
        'sku',o.sku,'currency','INR','subtotal_minor',o.amount_minor,'gst_minor',0,'total_minor',o.amount_minor,
        'tax_mode',o.tax_mode,'payment_id',payment_ref,'gateway_order_id',o.gateway_order_id,
        'starts_at',starts,'ends_at',ends,'catalog_version',o.catalog_version,'terms_version',o.terms_version);
    INSERT INTO commercial_live_invoices(order_id,invoice_number,issued_at,snapshot)
        VALUES(o.id,invoice,paid,snapshot);
    INSERT INTO commercial_live_outbox(event_key,plant_id,order_id,recipient_user,recipient,subject,body)
    VALUES('invoice/'||o.id,plant,o.id,o.payer_id,o.billing_email,
        'TrackMyRMC payment confirmed - '||invoice,
        'Payment verified. Commercial invoice '||invoice||E'\nSeller: '||o.seller_name||E'\n'||o.seller_address||
        E'\nBuyer: '||o.billing_name||E'\n'||o.billing_address||E'\nPackage: '||o.sku||
        E'\nPaid INR: '||to_char(o.amount_minor::numeric/100,'FM999999990.00')||E'\nGST not collected. Not a GST tax invoice.'||
        E'\nPayment reference: '||payment_ref||E'\nService period: '||(starts AT TIME ZONE 'Asia/Kolkata')::text||
        ' IST to '||(ends AT TIME ZONE 'Asia/Kolkata')::text||E' IST\nSupport: +91 74982 86760 / support@trackmyrmc.com');
    INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
        VALUES(o.payer_id,'commercial.payment.verified','commercial_order',o.id::text,
        jsonb_build_object('plant_id',plant,'invoice',invoice,'amount_minor',o.amount_minor,'sku',o.sku));
    RETURN o.id;
END;
$$;)
    ) OR NOT EXISTS(
        SELECT 1 FROM plant_listing_requests WHERE plant_id=plant AND status='APPROVED') THEN
        RAISE EXCEPTION 'Invalid verified payment or plant approval' USING ERRCODE='23514';
    END IF;
    days := CASE o.sku WHEN 'PROMOTION_7D' THEN 7 WHEN 'PROMOTION_15D' THEN 15 WHEN 'PROMOTION_30D' THEN 30 END;
    months := CASE o.sku WHEN 'ESSENTIAL_1M' THEN 1 WHEN 'PROFESSIONAL_3M' THEN 3
        WHEN 'BUSINESS_6M' THEN 6 WHEN 'ENTERPRISE_12M' THEN 12 END;
    INSERT INTO plant_plan_payments(plant_id,order_number,amount,gateway_order_id,payment_status,paid_at)
        VALUES(plant,o.gateway_order_id,o.amount_minor::numeric/100,o.gateway_order_id,'PAID',paid)
        RETURNING id INTO payment;
    IF days IS NULL THEN
        SELECT GREATEST(paid,COALESCE(MAX(current_period_end),paid)) INTO starts
          FROM plant_plan_subscriptions WHERE plant_id=plant AND status='ACTIVE';
        ends := ((starts AT TIME ZONE 'Asia/Kolkata') + make_interval(months => months)) AT TIME ZONE 'Asia/Kolkata';
        INSERT INTO plant_subscription_plans(plan_code,name,monthly_price,features,is_active)
        VALUES(o.sku,CASE o.sku WHEN 'ESSENTIAL_1M' THEN 'Essential Monthly'
            WHEN 'PROFESSIONAL_3M' THEN 'Professional Quarterly'
            WHEN 'BUSINESS_6M' THEN 'Business Plus' ELSE 'Enterprise 360 Annual' END,
            round(o.amount_minor::numeric/(100*months),2),'[]'::jsonb,TRUE)
        ON CONFLICT(plan_code) DO NOTHING;
        SELECT id INTO STRICT plan FROM plant_subscription_plans WHERE plan_code=o.sku;
        INSERT INTO plant_plan_subscriptions(plant_id,plan_id,status,current_period_start,current_period_end)
        VALUES(plant,plan,'ACTIVE',starts,ends) RETURNING id INTO sub;
    ELSE
        PERFORM record_verified_plant_promotion_cycle(plant,days,payment);
        SELECT GREATEST(paid,COALESCE(ends_at,paid)) INTO starts FROM plant_promotions
            WHERE plant_id=plant AND status NOT IN ('PAUSED','REVOKED') AND
            NOT (status='ACTIVE' AND ends_at IS NULL) FOR UPDATE;
        IF NOT FOUND THEN
            IF EXISTS(SELECT 1 FROM plant_promotions WHERE plant_id=plant) THEN
                RAISE EXCEPTION 'Promotion requires review' USING ERRCODE='23514';
            END IF;
            starts := paid;
        END IF;
        ends := starts + make_interval(days => days);
        INSERT INTO plant_promotions(plant_id,radius_km,status,starts_at,ends_at,audit_reason)
        VALUES(plant,30,'ACTIVE',paid,ends,'Verified commercial payment')
        ON CONFLICT(plant_id) DO UPDATE SET ends_at=EXCLUDED.ends_at,status='ACTIVE',
            starts_at=CASE WHEN plant_promotions.status='ACTIVE' AND plant_promotions.ends_at>paid
                THEN plant_promotions.starts_at ELSE paid END,
            audit_reason='Verified commercial payment',updated_at=paid
        RETURNING id INTO promo;
    END IF;
    INSERT INTO commercial_live_entitlements(order_id,plant_id,payment_id,subscription_id,promotion_id,starts_at,ends_at,sku)
        VALUES(o.id,plant,payment,sub,promo,starts,ends,o.sku);
    UPDATE commercial_live_orders SET status='VERIFIED',provider_payment_id=payment_ref,verified_at=paid,
        next_reconcile_at=paid+INTERVAL '1 hour' WHERE id=o.id;
    fiscal := EXTRACT(YEAR FROM (paid AT TIME ZONE 'Asia/Kolkata') - INTERVAL '3 months')::integer;
    INSERT INTO commercial_invoice_sequences(fiscal_year,last_number) VALUES(fiscal,1)
    ON CONFLICT(fiscal_year) DO UPDATE SET last_number=commercial_invoice_sequences.last_number+1
    RETURNING last_number INTO seq;
    invoice := 'TMR-'||right(fiscal::text,2)||'-'||lpad(seq::text,8,'0');
    snapshot := jsonb_build_object('document_type','COMMERCIAL_INVOICE','invoice_number',invoice,
        'issued_at',paid,'seller_name',o.seller_name,'seller_address',o.seller_address,
        'buyer_name',o.billing_name,'buyer_address',o.billing_address,'buyer_email',o.billing_email,
        'sku',o.sku,'currency','INR','subtotal_minor',o.amount_minor,'gst_minor',0,'total_minor',o.amount_minor,
        'tax_mode',o.tax_mode,'payment_id',payment_ref,'gateway_order_id',o.gateway_order_id,
        'starts_at',starts,'ends_at',ends,'catalog_version',o.catalog_version,'terms_version',o.terms_version);
    INSERT INTO commercial_live_invoices(order_id,invoice_number,issued_at,snapshot)
        VALUES(o.id,invoice,paid,snapshot);
    INSERT INTO commercial_live_outbox(event_key,plant_id,order_id,recipient_user,recipient,subject,body)
    VALUES('invoice/'||o.id,plant,o.id,o.payer_id,o.billing_email,
        'TrackMyRMC payment confirmed - '||invoice,
        'Payment verified. Commercial invoice '||invoice||E'\nSeller: '||o.seller_name||E'\n'||o.seller_address||
        E'\nBuyer: '||o.billing_name||E'\n'||o.billing_address||E'\nPackage: '||o.sku||
        E'\nPaid INR: '||to_char(o.amount_minor::numeric/100,'FM999999990.00')||E'\nGST not collected. Not a GST tax invoice.'||
        E'\nPayment reference: '||payment_ref||E'\nService period: '||(starts AT TIME ZONE 'Asia/Kolkata')::text||
        ' IST to '||(ends AT TIME ZONE 'Asia/Kolkata')::text||E' IST\nSupport: +91 74982 86760 / support@trackmyrmc.com');
    INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
        VALUES(o.payer_id,'commercial.payment.verified','commercial_order',o.id::text,
        jsonb_build_object('plant_id',plant,'invoice',invoice,'amount_minor',o.amount_minor,'sku',o.sku));
    RETURN o.id;
END;
$$; THEN o.session_id ELSE o.gateway_order_id END,
        'starts_at',starts,'ends_at',ends,'catalog_version',o.catalog_version,'terms_version',o.terms_version);
    INSERT INTO commercial_live_invoices(order_id,invoice_number,issued_at,snapshot)
        VALUES(o.id,invoice,paid,snapshot);
    INSERT INTO commercial_live_outbox(event_key,plant_id,order_id,recipient_user,recipient,subject,body)
    VALUES('invoice/'||o.id,plant,o.id,o.payer_id,o.billing_email,
        'TrackMyRMC payment confirmed - '||invoice,
        'Payment verified. Commercial invoice '||invoice||E'\nSeller: '||o.seller_name||E'\n'||o.seller_address||
        E'\nBuyer: '||o.billing_name||E'\n'||o.billing_address||E'\nPackage: '||o.sku||
        E'\nPaid INR: '||to_char(o.amount_minor::numeric/100,'FM999999990.00')||E'\nGST not collected. Not a GST tax invoice.'||
        E'\nPayment reference: '||payment_ref||E'\nService period: '||(starts AT TIME ZONE 'Asia/Kolkata')::text||
        ' IST to '||(ends AT TIME ZONE 'Asia/Kolkata')::text||E' IST\nSupport: +91 74982 86760 / support@trackmyrmc.com');
    INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
        VALUES(o.payer_id,'commercial.payment.verified','commercial_order',o.id::text,
        jsonb_build_object('plant_id',plant,'invoice',invoice,'amount_minor',o.amount_minor,'sku',o.sku));
    RETURN o.id;
END;
$$; AND payment_ref ~ '^pay_[A-Za-z0-9]{1,80} OR NOT EXISTS(
        SELECT 1 FROM plant_listing_requests WHERE plant_id=plant AND status='APPROVED') THEN
        RAISE EXCEPTION 'Invalid verified payment or plant approval' USING ERRCODE='23514';
    END IF;
    days := CASE o.sku WHEN 'PROMOTION_7D' THEN 7 WHEN 'PROMOTION_15D' THEN 15 WHEN 'PROMOTION_30D' THEN 30 END;
    months := CASE o.sku WHEN 'ESSENTIAL_1M' THEN 1 WHEN 'PROFESSIONAL_3M' THEN 3
        WHEN 'BUSINESS_6M' THEN 6 WHEN 'ENTERPRISE_12M' THEN 12 END;
    INSERT INTO plant_plan_payments(plant_id,order_number,amount,gateway_order_id,payment_status,paid_at)
        VALUES(plant,o.gateway_order_id,o.amount_minor::numeric/100,o.gateway_order_id,'PAID',paid)
        RETURNING id INTO payment;
    IF days IS NULL THEN
        SELECT GREATEST(paid,COALESCE(MAX(current_period_end),paid)) INTO starts
          FROM plant_plan_subscriptions WHERE plant_id=plant AND status='ACTIVE';
        ends := ((starts AT TIME ZONE 'Asia/Kolkata') + make_interval(months => months)) AT TIME ZONE 'Asia/Kolkata';
        INSERT INTO plant_subscription_plans(plan_code,name,monthly_price,features,is_active)
        VALUES(o.sku,CASE o.sku WHEN 'ESSENTIAL_1M' THEN 'Essential Monthly'
            WHEN 'PROFESSIONAL_3M' THEN 'Professional Quarterly'
            WHEN 'BUSINESS_6M' THEN 'Business Plus' ELSE 'Enterprise 360 Annual' END,
            round(o.amount_minor::numeric/(100*months),2),'[]'::jsonb,TRUE)
        ON CONFLICT(plan_code) DO NOTHING;
        SELECT id INTO STRICT plan FROM plant_subscription_plans WHERE plan_code=o.sku;
        INSERT INTO plant_plan_subscriptions(plant_id,plan_id,status,current_period_start,current_period_end)
        VALUES(plant,plan,'ACTIVE',starts,ends) RETURNING id INTO sub;
    ELSE
        PERFORM record_verified_plant_promotion_cycle(plant,days,payment);
        SELECT GREATEST(paid,COALESCE(ends_at,paid)) INTO starts FROM plant_promotions
            WHERE plant_id=plant AND status NOT IN ('PAUSED','REVOKED') AND
            NOT (status='ACTIVE' AND ends_at IS NULL) FOR UPDATE;
        IF NOT FOUND THEN
            IF EXISTS(SELECT 1 FROM plant_promotions WHERE plant_id=plant) THEN
                RAISE EXCEPTION 'Promotion requires review' USING ERRCODE='23514';
            END IF;
            starts := paid;
        END IF;
        ends := starts + make_interval(days => days);
        INSERT INTO plant_promotions(plant_id,radius_km,status,starts_at,ends_at,audit_reason)
        VALUES(plant,30,'ACTIVE',paid,ends,'Verified commercial payment')
        ON CONFLICT(plant_id) DO UPDATE SET ends_at=EXCLUDED.ends_at,status='ACTIVE',
            starts_at=CASE WHEN plant_promotions.status='ACTIVE' AND plant_promotions.ends_at>paid
                THEN plant_promotions.starts_at ELSE paid END,
            audit_reason='Verified commercial payment',updated_at=paid
        RETURNING id INTO promo;
    END IF;
    INSERT INTO commercial_live_entitlements(order_id,plant_id,payment_id,subscription_id,promotion_id,starts_at,ends_at,sku)
        VALUES(o.id,plant,payment,sub,promo,starts,ends,o.sku);
    UPDATE commercial_live_orders SET status='VERIFIED',provider_payment_id=payment_ref,verified_at=paid,
        next_reconcile_at=paid+INTERVAL '1 hour' WHERE id=o.id;
    fiscal := EXTRACT(YEAR FROM (paid AT TIME ZONE 'Asia/Kolkata') - INTERVAL '3 months')::integer;
    INSERT INTO commercial_invoice_sequences(fiscal_year,last_number) VALUES(fiscal,1)
    ON CONFLICT(fiscal_year) DO UPDATE SET last_number=commercial_invoice_sequences.last_number+1
    RETURNING last_number INTO seq;
    invoice := 'TMR-'||right(fiscal::text,2)||'-'||lpad(seq::text,8,'0');
    snapshot := jsonb_build_object('document_type','COMMERCIAL_INVOICE','invoice_number',invoice,
        'issued_at',paid,'seller_name',o.seller_name,'seller_address',o.seller_address,
        'buyer_name',o.billing_name,'buyer_address',o.billing_address,'buyer_email',o.billing_email,
        'sku',o.sku,'currency','INR','subtotal_minor',o.amount_minor,'gst_minor',0,'total_minor',o.amount_minor,
        'tax_mode',o.tax_mode,'payment_id',payment_ref,'gateway_order_id',o.gateway_order_id,
        'starts_at',starts,'ends_at',ends,'catalog_version',o.catalog_version,'terms_version',o.terms_version);
    INSERT INTO commercial_live_invoices(order_id,invoice_number,issued_at,snapshot)
        VALUES(o.id,invoice,paid,snapshot);
    INSERT INTO commercial_live_outbox(event_key,plant_id,order_id,recipient_user,recipient,subject,body)
    VALUES('invoice/'||o.id,plant,o.id,o.payer_id,o.billing_email,
        'TrackMyRMC payment confirmed - '||invoice,
        'Payment verified. Commercial invoice '||invoice||E'\nSeller: '||o.seller_name||E'\n'||o.seller_address||
        E'\nBuyer: '||o.billing_name||E'\n'||o.billing_address||E'\nPackage: '||o.sku||
        E'\nPaid INR: '||to_char(o.amount_minor::numeric/100,'FM999999990.00')||E'\nGST not collected. Not a GST tax invoice.'||
        E'\nPayment reference: '||payment_ref||E'\nService period: '||(starts AT TIME ZONE 'Asia/Kolkata')::text||
        ' IST to '||(ends AT TIME ZONE 'Asia/Kolkata')::text||E' IST\nSupport: +91 74982 86760 / support@trackmyrmc.com');
    INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
        VALUES(o.payer_id,'commercial.payment.verified','commercial_order',o.id::text,
        jsonb_build_object('plant_id',plant,'invoice',invoice,'amount_minor',o.amount_minor,'sku',o.sku));
    RETURN o.id;
END;
$$; AND o.session_id ~ '^order_[A-Za-z0-9]{1,80} OR NOT EXISTS(
        SELECT 1 FROM plant_listing_requests WHERE plant_id=plant AND status='APPROVED') THEN
        RAISE EXCEPTION 'Invalid verified payment or plant approval' USING ERRCODE='23514';
    END IF;
    days := CASE o.sku WHEN 'PROMOTION_7D' THEN 7 WHEN 'PROMOTION_15D' THEN 15 WHEN 'PROMOTION_30D' THEN 30 END;
    months := CASE o.sku WHEN 'ESSENTIAL_1M' THEN 1 WHEN 'PROFESSIONAL_3M' THEN 3
        WHEN 'BUSINESS_6M' THEN 6 WHEN 'ENTERPRISE_12M' THEN 12 END;
    INSERT INTO plant_plan_payments(plant_id,order_number,amount,gateway_order_id,payment_status,paid_at)
        VALUES(plant,o.gateway_order_id,o.amount_minor::numeric/100,o.gateway_order_id,'PAID',paid)
        RETURNING id INTO payment;
    IF days IS NULL THEN
        SELECT GREATEST(paid,COALESCE(MAX(current_period_end),paid)) INTO starts
          FROM plant_plan_subscriptions WHERE plant_id=plant AND status='ACTIVE';
        ends := ((starts AT TIME ZONE 'Asia/Kolkata') + make_interval(months => months)) AT TIME ZONE 'Asia/Kolkata';
        INSERT INTO plant_subscription_plans(plan_code,name,monthly_price,features,is_active)
        VALUES(o.sku,CASE o.sku WHEN 'ESSENTIAL_1M' THEN 'Essential Monthly'
            WHEN 'PROFESSIONAL_3M' THEN 'Professional Quarterly'
            WHEN 'BUSINESS_6M' THEN 'Business Plus' ELSE 'Enterprise 360 Annual' END,
            round(o.amount_minor::numeric/(100*months),2),'[]'::jsonb,TRUE)
        ON CONFLICT(plan_code) DO NOTHING;
        SELECT id INTO STRICT plan FROM plant_subscription_plans WHERE plan_code=o.sku;
        INSERT INTO plant_plan_subscriptions(plant_id,plan_id,status,current_period_start,current_period_end)
        VALUES(plant,plan,'ACTIVE',starts,ends) RETURNING id INTO sub;
    ELSE
        PERFORM record_verified_plant_promotion_cycle(plant,days,payment);
        SELECT GREATEST(paid,COALESCE(ends_at,paid)) INTO starts FROM plant_promotions
            WHERE plant_id=plant AND status NOT IN ('PAUSED','REVOKED') AND
            NOT (status='ACTIVE' AND ends_at IS NULL) FOR UPDATE;
        IF NOT FOUND THEN
            IF EXISTS(SELECT 1 FROM plant_promotions WHERE plant_id=plant) THEN
                RAISE EXCEPTION 'Promotion requires review' USING ERRCODE='23514';
            END IF;
            starts := paid;
        END IF;
        ends := starts + make_interval(days => days);
        INSERT INTO plant_promotions(plant_id,radius_km,status,starts_at,ends_at,audit_reason)
        VALUES(plant,30,'ACTIVE',paid,ends,'Verified commercial payment')
        ON CONFLICT(plant_id) DO UPDATE SET ends_at=EXCLUDED.ends_at,status='ACTIVE',
            starts_at=CASE WHEN plant_promotions.status='ACTIVE' AND plant_promotions.ends_at>paid
                THEN plant_promotions.starts_at ELSE paid END,
            audit_reason='Verified commercial payment',updated_at=paid
        RETURNING id INTO promo;
    END IF;
    INSERT INTO commercial_live_entitlements(order_id,plant_id,payment_id,subscription_id,promotion_id,starts_at,ends_at,sku)
        VALUES(o.id,plant,payment,sub,promo,starts,ends,o.sku);
    UPDATE commercial_live_orders SET status='VERIFIED',provider_payment_id=payment_ref,verified_at=paid,
        next_reconcile_at=paid+INTERVAL '1 hour' WHERE id=o.id;
    fiscal := EXTRACT(YEAR FROM (paid AT TIME ZONE 'Asia/Kolkata') - INTERVAL '3 months')::integer;
    INSERT INTO commercial_invoice_sequences(fiscal_year,last_number) VALUES(fiscal,1)
    ON CONFLICT(fiscal_year) DO UPDATE SET last_number=commercial_invoice_sequences.last_number+1
    RETURNING last_number INTO seq;
    invoice := 'TMR-'||right(fiscal::text,2)||'-'||lpad(seq::text,8,'0');
    snapshot := jsonb_build_object('document_type','COMMERCIAL_INVOICE','invoice_number',invoice,
        'issued_at',paid,'seller_name',o.seller_name,'seller_address',o.seller_address,
        'buyer_name',o.billing_name,'buyer_address',o.billing_address,'buyer_email',o.billing_email,
        'sku',o.sku,'currency','INR','subtotal_minor',o.amount_minor,'gst_minor',0,'total_minor',o.amount_minor,
        'tax_mode',o.tax_mode,'payment_id',payment_ref,'gateway_order_id',o.gateway_order_id,
        'starts_at',starts,'ends_at',ends,'catalog_version',o.catalog_version,'terms_version',o.terms_version);
    INSERT INTO commercial_live_invoices(order_id,invoice_number,issued_at,snapshot)
        VALUES(o.id,invoice,paid,snapshot);
    INSERT INTO commercial_live_outbox(event_key,plant_id,order_id,recipient_user,recipient,subject,body)
    VALUES('invoice/'||o.id,plant,o.id,o.payer_id,o.billing_email,
        'TrackMyRMC payment confirmed - '||invoice,
        'Payment verified. Commercial invoice '||invoice||E'\nSeller: '||o.seller_name||E'\n'||o.seller_address||
        E'\nBuyer: '||o.billing_name||E'\n'||o.billing_address||E'\nPackage: '||o.sku||
        E'\nPaid INR: '||to_char(o.amount_minor::numeric/100,'FM999999990.00')||E'\nGST not collected. Not a GST tax invoice.'||
        E'\nPayment reference: '||payment_ref||E'\nService period: '||(starts AT TIME ZONE 'Asia/Kolkata')::text||
        ' IST to '||(ends AT TIME ZONE 'Asia/Kolkata')::text||E' IST\nSupport: +91 74982 86760 / support@trackmyrmc.com');
    INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
        VALUES(o.payer_id,'commercial.payment.verified','commercial_order',o.id::text,
        jsonb_build_object('plant_id',plant,'invoice',invoice,'amount_minor',o.amount_minor,'sku',o.sku));
    RETURN o.id;
END;
$$;)
        OR (o.gateway_order_id !~ '^rz[lr]_[0-9a-f]{32} OR NOT EXISTS(
        SELECT 1 FROM plant_listing_requests WHERE plant_id=plant AND status='APPROVED') THEN
        RAISE EXCEPTION 'Invalid verified payment or plant approval' USING ERRCODE='23514';
    END IF;
    days := CASE o.sku WHEN 'PROMOTION_7D' THEN 7 WHEN 'PROMOTION_15D' THEN 15 WHEN 'PROMOTION_30D' THEN 30 END;
    months := CASE o.sku WHEN 'ESSENTIAL_1M' THEN 1 WHEN 'PROFESSIONAL_3M' THEN 3
        WHEN 'BUSINESS_6M' THEN 6 WHEN 'ENTERPRISE_12M' THEN 12 END;
    INSERT INTO plant_plan_payments(plant_id,order_number,amount,gateway_order_id,payment_status,paid_at)
        VALUES(plant,o.gateway_order_id,o.amount_minor::numeric/100,o.gateway_order_id,'PAID',paid)
        RETURNING id INTO payment;
    IF days IS NULL THEN
        SELECT GREATEST(paid,COALESCE(MAX(current_period_end),paid)) INTO starts
          FROM plant_plan_subscriptions WHERE plant_id=plant AND status='ACTIVE';
        ends := ((starts AT TIME ZONE 'Asia/Kolkata') + make_interval(months => months)) AT TIME ZONE 'Asia/Kolkata';
        INSERT INTO plant_subscription_plans(plan_code,name,monthly_price,features,is_active)
        VALUES(o.sku,CASE o.sku WHEN 'ESSENTIAL_1M' THEN 'Essential Monthly'
            WHEN 'PROFESSIONAL_3M' THEN 'Professional Quarterly'
            WHEN 'BUSINESS_6M' THEN 'Business Plus' ELSE 'Enterprise 360 Annual' END,
            round(o.amount_minor::numeric/(100*months),2),'[]'::jsonb,TRUE)
        ON CONFLICT(plan_code) DO NOTHING;
        SELECT id INTO STRICT plan FROM plant_subscription_plans WHERE plan_code=o.sku;
        INSERT INTO plant_plan_subscriptions(plant_id,plan_id,status,current_period_start,current_period_end)
        VALUES(plant,plan,'ACTIVE',starts,ends) RETURNING id INTO sub;
    ELSE
        PERFORM record_verified_plant_promotion_cycle(plant,days,payment);
        SELECT GREATEST(paid,COALESCE(ends_at,paid)) INTO starts FROM plant_promotions
            WHERE plant_id=plant AND status NOT IN ('PAUSED','REVOKED') AND
            NOT (status='ACTIVE' AND ends_at IS NULL) FOR UPDATE;
        IF NOT FOUND THEN
            IF EXISTS(SELECT 1 FROM plant_promotions WHERE plant_id=plant) THEN
                RAISE EXCEPTION 'Promotion requires review' USING ERRCODE='23514';
            END IF;
            starts := paid;
        END IF;
        ends := starts + make_interval(days => days);
        INSERT INTO plant_promotions(plant_id,radius_km,status,starts_at,ends_at,audit_reason)
        VALUES(plant,30,'ACTIVE',paid,ends,'Verified commercial payment')
        ON CONFLICT(plant_id) DO UPDATE SET ends_at=EXCLUDED.ends_at,status='ACTIVE',
            starts_at=CASE WHEN plant_promotions.status='ACTIVE' AND plant_promotions.ends_at>paid
                THEN plant_promotions.starts_at ELSE paid END,
            audit_reason='Verified commercial payment',updated_at=paid
        RETURNING id INTO promo;
    END IF;
    INSERT INTO commercial_live_entitlements(order_id,plant_id,payment_id,subscription_id,promotion_id,starts_at,ends_at,sku)
        VALUES(o.id,plant,payment,sub,promo,starts,ends,o.sku);
    UPDATE commercial_live_orders SET status='VERIFIED',provider_payment_id=payment_ref,verified_at=paid,
        next_reconcile_at=paid+INTERVAL '1 hour' WHERE id=o.id;
    fiscal := EXTRACT(YEAR FROM (paid AT TIME ZONE 'Asia/Kolkata') - INTERVAL '3 months')::integer;
    INSERT INTO commercial_invoice_sequences(fiscal_year,last_number) VALUES(fiscal,1)
    ON CONFLICT(fiscal_year) DO UPDATE SET last_number=commercial_invoice_sequences.last_number+1
    RETURNING last_number INTO seq;
    invoice := 'TMR-'||right(fiscal::text,2)||'-'||lpad(seq::text,8,'0');
    snapshot := jsonb_build_object('document_type','COMMERCIAL_INVOICE','invoice_number',invoice,
        'issued_at',paid,'seller_name',o.seller_name,'seller_address',o.seller_address,
        'buyer_name',o.billing_name,'buyer_address',o.billing_address,'buyer_email',o.billing_email,
        'sku',o.sku,'currency','INR','subtotal_minor',o.amount_minor,'gst_minor',0,'total_minor',o.amount_minor,
        'tax_mode',o.tax_mode,'payment_id',payment_ref,'gateway_order_id',o.gateway_order_id,
        'starts_at',starts,'ends_at',ends,'catalog_version',o.catalog_version,'terms_version',o.terms_version);
    INSERT INTO commercial_live_invoices(order_id,invoice_number,issued_at,snapshot)
        VALUES(o.id,invoice,paid,snapshot);
    INSERT INTO commercial_live_outbox(event_key,plant_id,order_id,recipient_user,recipient,subject,body)
    VALUES('invoice/'||o.id,plant,o.id,o.payer_id,o.billing_email,
        'TrackMyRMC payment confirmed - '||invoice,
        'Payment verified. Commercial invoice '||invoice||E'\nSeller: '||o.seller_name||E'\n'||o.seller_address||
        E'\nBuyer: '||o.billing_name||E'\n'||o.billing_address||E'\nPackage: '||o.sku||
        E'\nPaid INR: '||to_char(o.amount_minor::numeric/100,'FM999999990.00')||E'\nGST not collected. Not a GST tax invoice.'||
        E'\nPayment reference: '||payment_ref||E'\nService period: '||(starts AT TIME ZONE 'Asia/Kolkata')::text||
        ' IST to '||(ends AT TIME ZONE 'Asia/Kolkata')::text||E' IST\nSupport: +91 74982 86760 / support@trackmyrmc.com');
    INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
        VALUES(o.payer_id,'commercial.payment.verified','commercial_order',o.id::text,
        jsonb_build_object('plant_id',plant,'invoice',invoice,'amount_minor',o.amount_minor,'sku',o.sku));
    RETURN o.id;
END;
$$; AND payment_ref ~ '^[0-9]{1,100} OR NOT EXISTS(
        SELECT 1 FROM plant_listing_requests WHERE plant_id=plant AND status='APPROVED') THEN
        RAISE EXCEPTION 'Invalid verified payment or plant approval' USING ERRCODE='23514';
    END IF;
    days := CASE o.sku WHEN 'PROMOTION_7D' THEN 7 WHEN 'PROMOTION_15D' THEN 15 WHEN 'PROMOTION_30D' THEN 30 END;
    months := CASE o.sku WHEN 'ESSENTIAL_1M' THEN 1 WHEN 'PROFESSIONAL_3M' THEN 3
        WHEN 'BUSINESS_6M' THEN 6 WHEN 'ENTERPRISE_12M' THEN 12 END;
    INSERT INTO plant_plan_payments(plant_id,order_number,amount,gateway_order_id,payment_status,paid_at)
        VALUES(plant,o.gateway_order_id,o.amount_minor::numeric/100,o.gateway_order_id,'PAID',paid)
        RETURNING id INTO payment;
    IF days IS NULL THEN
        SELECT GREATEST(paid,COALESCE(MAX(current_period_end),paid)) INTO starts
          FROM plant_plan_subscriptions WHERE plant_id=plant AND status='ACTIVE';
        ends := ((starts AT TIME ZONE 'Asia/Kolkata') + make_interval(months => months)) AT TIME ZONE 'Asia/Kolkata';
        INSERT INTO plant_subscription_plans(plan_code,name,monthly_price,features,is_active)
        VALUES(o.sku,CASE o.sku WHEN 'ESSENTIAL_1M' THEN 'Essential Monthly'
            WHEN 'PROFESSIONAL_3M' THEN 'Professional Quarterly'
            WHEN 'BUSINESS_6M' THEN 'Business Plus' ELSE 'Enterprise 360 Annual' END,
            round(o.amount_minor::numeric/(100*months),2),'[]'::jsonb,TRUE)
        ON CONFLICT(plan_code) DO NOTHING;
        SELECT id INTO STRICT plan FROM plant_subscription_plans WHERE plan_code=o.sku;
        INSERT INTO plant_plan_subscriptions(plant_id,plan_id,status,current_period_start,current_period_end)
        VALUES(plant,plan,'ACTIVE',starts,ends) RETURNING id INTO sub;
    ELSE
        PERFORM record_verified_plant_promotion_cycle(plant,days,payment);
        SELECT GREATEST(paid,COALESCE(ends_at,paid)) INTO starts FROM plant_promotions
            WHERE plant_id=plant AND status NOT IN ('PAUSED','REVOKED') AND
            NOT (status='ACTIVE' AND ends_at IS NULL) FOR UPDATE;
        IF NOT FOUND THEN
            IF EXISTS(SELECT 1 FROM plant_promotions WHERE plant_id=plant) THEN
                RAISE EXCEPTION 'Promotion requires review' USING ERRCODE='23514';
            END IF;
            starts := paid;
        END IF;
        ends := starts + make_interval(days => days);
        INSERT INTO plant_promotions(plant_id,radius_km,status,starts_at,ends_at,audit_reason)
        VALUES(plant,30,'ACTIVE',paid,ends,'Verified commercial payment')
        ON CONFLICT(plant_id) DO UPDATE SET ends_at=EXCLUDED.ends_at,status='ACTIVE',
            starts_at=CASE WHEN plant_promotions.status='ACTIVE' AND plant_promotions.ends_at>paid
                THEN plant_promotions.starts_at ELSE paid END,
            audit_reason='Verified commercial payment',updated_at=paid
        RETURNING id INTO promo;
    END IF;
    INSERT INTO commercial_live_entitlements(order_id,plant_id,payment_id,subscription_id,promotion_id,starts_at,ends_at,sku)
        VALUES(o.id,plant,payment,sub,promo,starts,ends,o.sku);
    UPDATE commercial_live_orders SET status='VERIFIED',provider_payment_id=payment_ref,verified_at=paid,
        next_reconcile_at=paid+INTERVAL '1 hour' WHERE id=o.id;
    fiscal := EXTRACT(YEAR FROM (paid AT TIME ZONE 'Asia/Kolkata') - INTERVAL '3 months')::integer;
    INSERT INTO commercial_invoice_sequences(fiscal_year,last_number) VALUES(fiscal,1)
    ON CONFLICT(fiscal_year) DO UPDATE SET last_number=commercial_invoice_sequences.last_number+1
    RETURNING last_number INTO seq;
    invoice := 'TMR-'||right(fiscal::text,2)||'-'||lpad(seq::text,8,'0');
    snapshot := jsonb_build_object('document_type','COMMERCIAL_INVOICE','invoice_number',invoice,
        'issued_at',paid,'seller_name',o.seller_name,'seller_address',o.seller_address,
        'buyer_name',o.billing_name,'buyer_address',o.billing_address,'buyer_email',o.billing_email,
        'sku',o.sku,'currency','INR','subtotal_minor',o.amount_minor,'gst_minor',0,'total_minor',o.amount_minor,
        'tax_mode',o.tax_mode,'payment_id',payment_ref,'gateway_order_id',o.gateway_order_id,
        'starts_at',starts,'ends_at',ends,'catalog_version',o.catalog_version,'terms_version',o.terms_version);
    INSERT INTO commercial_live_invoices(order_id,invoice_number,issued_at,snapshot)
        VALUES(o.id,invoice,paid,snapshot);
    INSERT INTO commercial_live_outbox(event_key,plant_id,order_id,recipient_user,recipient,subject,body)
    VALUES('invoice/'||o.id,plant,o.id,o.payer_id,o.billing_email,
        'TrackMyRMC payment confirmed - '||invoice,
        'Payment verified. Commercial invoice '||invoice||E'\nSeller: '||o.seller_name||E'\n'||o.seller_address||
        E'\nBuyer: '||o.billing_name||E'\n'||o.billing_address||E'\nPackage: '||o.sku||
        E'\nPaid INR: '||to_char(o.amount_minor::numeric/100,'FM999999990.00')||E'\nGST not collected. Not a GST tax invoice.'||
        E'\nPayment reference: '||payment_ref||E'\nService period: '||(starts AT TIME ZONE 'Asia/Kolkata')::text||
        ' IST to '||(ends AT TIME ZONE 'Asia/Kolkata')::text||E' IST\nSupport: +91 74982 86760 / support@trackmyrmc.com');
    INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
        VALUES(o.payer_id,'commercial.payment.verified','commercial_order',o.id::text,
        jsonb_build_object('plant_id',plant,'invoice',invoice,'amount_minor',o.amount_minor,'sku',o.sku));
    RETURN o.id;
END;
$$;)
    ) OR NOT EXISTS(
        SELECT 1 FROM plant_listing_requests WHERE plant_id=plant AND status='APPROVED') THEN
        RAISE EXCEPTION 'Invalid verified payment or plant approval' USING ERRCODE='23514';
    END IF;
    days := CASE o.sku WHEN 'PROMOTION_7D' THEN 7 WHEN 'PROMOTION_15D' THEN 15 WHEN 'PROMOTION_30D' THEN 30 END;
    months := CASE o.sku WHEN 'ESSENTIAL_1M' THEN 1 WHEN 'PROFESSIONAL_3M' THEN 3
        WHEN 'BUSINESS_6M' THEN 6 WHEN 'ENTERPRISE_12M' THEN 12 END;
    INSERT INTO plant_plan_payments(plant_id,order_number,amount,gateway_order_id,payment_status,paid_at)
        VALUES(plant,o.gateway_order_id,o.amount_minor::numeric/100,o.gateway_order_id,'PAID',paid)
        RETURNING id INTO payment;
    IF days IS NULL THEN
        SELECT GREATEST(paid,COALESCE(MAX(current_period_end),paid)) INTO starts
          FROM plant_plan_subscriptions WHERE plant_id=plant AND status='ACTIVE';
        ends := ((starts AT TIME ZONE 'Asia/Kolkata') + make_interval(months => months)) AT TIME ZONE 'Asia/Kolkata';
        INSERT INTO plant_subscription_plans(plan_code,name,monthly_price,features,is_active)
        VALUES(o.sku,CASE o.sku WHEN 'ESSENTIAL_1M' THEN 'Essential Monthly'
            WHEN 'PROFESSIONAL_3M' THEN 'Professional Quarterly'
            WHEN 'BUSINESS_6M' THEN 'Business Plus' ELSE 'Enterprise 360 Annual' END,
            round(o.amount_minor::numeric/(100*months),2),'[]'::jsonb,TRUE)
        ON CONFLICT(plan_code) DO NOTHING;
        SELECT id INTO STRICT plan FROM plant_subscription_plans WHERE plan_code=o.sku;
        INSERT INTO plant_plan_subscriptions(plant_id,plan_id,status,current_period_start,current_period_end)
        VALUES(plant,plan,'ACTIVE',starts,ends) RETURNING id INTO sub;
    ELSE
        PERFORM record_verified_plant_promotion_cycle(plant,days,payment);
        SELECT GREATEST(paid,COALESCE(ends_at,paid)) INTO starts FROM plant_promotions
            WHERE plant_id=plant AND status NOT IN ('PAUSED','REVOKED') AND
            NOT (status='ACTIVE' AND ends_at IS NULL) FOR UPDATE;
        IF NOT FOUND THEN
            IF EXISTS(SELECT 1 FROM plant_promotions WHERE plant_id=plant) THEN
                RAISE EXCEPTION 'Promotion requires review' USING ERRCODE='23514';
            END IF;
            starts := paid;
        END IF;
        ends := starts + make_interval(days => days);
        INSERT INTO plant_promotions(plant_id,radius_km,status,starts_at,ends_at,audit_reason)
        VALUES(plant,30,'ACTIVE',paid,ends,'Verified commercial payment')
        ON CONFLICT(plant_id) DO UPDATE SET ends_at=EXCLUDED.ends_at,status='ACTIVE',
            starts_at=CASE WHEN plant_promotions.status='ACTIVE' AND plant_promotions.ends_at>paid
                THEN plant_promotions.starts_at ELSE paid END,
            audit_reason='Verified commercial payment',updated_at=paid
        RETURNING id INTO promo;
    END IF;
    INSERT INTO commercial_live_entitlements(order_id,plant_id,payment_id,subscription_id,promotion_id,starts_at,ends_at,sku)
        VALUES(o.id,plant,payment,sub,promo,starts,ends,o.sku);
    UPDATE commercial_live_orders SET status='VERIFIED',provider_payment_id=payment_ref,verified_at=paid,
        next_reconcile_at=paid+INTERVAL '1 hour' WHERE id=o.id;
    fiscal := EXTRACT(YEAR FROM (paid AT TIME ZONE 'Asia/Kolkata') - INTERVAL '3 months')::integer;
    INSERT INTO commercial_invoice_sequences(fiscal_year,last_number) VALUES(fiscal,1)
    ON CONFLICT(fiscal_year) DO UPDATE SET last_number=commercial_invoice_sequences.last_number+1
    RETURNING last_number INTO seq;
    invoice := 'TMR-'||right(fiscal::text,2)||'-'||lpad(seq::text,8,'0');
    snapshot := jsonb_build_object('document_type','COMMERCIAL_INVOICE','invoice_number',invoice,
        'issued_at',paid,'seller_name',o.seller_name,'seller_address',o.seller_address,
        'buyer_name',o.billing_name,'buyer_address',o.billing_address,'buyer_email',o.billing_email,
        'sku',o.sku,'currency','INR','subtotal_minor',o.amount_minor,'gst_minor',0,'total_minor',o.amount_minor,
        'tax_mode',o.tax_mode,'payment_id',payment_ref,'gateway_order_id',o.gateway_order_id,
        'starts_at',starts,'ends_at',ends,'catalog_version',o.catalog_version,'terms_version',o.terms_version);
    INSERT INTO commercial_live_invoices(order_id,invoice_number,issued_at,snapshot)
        VALUES(o.id,invoice,paid,snapshot);
    INSERT INTO commercial_live_outbox(event_key,plant_id,order_id,recipient_user,recipient,subject,body)
    VALUES('invoice/'||o.id,plant,o.id,o.payer_id,o.billing_email,
        'TrackMyRMC payment confirmed - '||invoice,
        'Payment verified. Commercial invoice '||invoice||E'\nSeller: '||o.seller_name||E'\n'||o.seller_address||
        E'\nBuyer: '||o.billing_name||E'\n'||o.billing_address||E'\nPackage: '||o.sku||
        E'\nPaid INR: '||to_char(o.amount_minor::numeric/100,'FM999999990.00')||E'\nGST not collected. Not a GST tax invoice.'||
        E'\nPayment reference: '||payment_ref||E'\nService period: '||(starts AT TIME ZONE 'Asia/Kolkata')::text||
        ' IST to '||(ends AT TIME ZONE 'Asia/Kolkata')::text||E' IST\nSupport: +91 74982 86760 / support@trackmyrmc.com');
    INSERT INTO audit_logs(user_id,action,resource_type,resource_id,metadata)
        VALUES(o.payer_id,'commercial.payment.verified','commercial_order',o.id::text,
        jsonb_build_object('plant_id',plant,'invoice',invoice,'amount_minor',o.amount_minor,'sku',o.sku));
    RETURN o.id;
END;
$$;
