-- Transactional central operator alerts. No historical backfill and no provider calls
-- in business transactions. Existing owner-registration queue is preserved.
CREATE TABLE central_operational_alerts (
    id UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    source TEXT NOT NULL,
    entity_id UUID NOT NULL,
    event TEXT NOT NULL,
    category TEXT NOT NULL CHECK (category IN ('order','quotation','plant','update')),
    permission TEXT NOT NULL CHECK (permission IN ('order.view','support.view','plant_owners.manage')),
    reference TEXT NOT NULL,
    parameters TEXT[] NOT NULL,
    status TEXT NOT NULL DEFAULT 'PENDING' CHECK (status IN (
        'PENDING','SENDING','ACCEPTED','SENT','DELIVERED','READ','FAILED','UNCERTAIN','SUPPRESSED','EXPIRED')),
    attempts INT NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    next_attempt_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    attempted_at TIMESTAMPTZ,
    provider_id VARCHAR(200) UNIQUE,
    last_error VARCHAR(64),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE(source,entity_id,event),
    CHECK (cardinality(parameters) = CASE category
        WHEN 'order' THEN 5 WHEN 'quotation' THEN 6 ELSE 3 END),
    CHECK (array_position(parameters,NULL) IS NULL)
);
CREATE INDEX central_operational_alerts_pending
    ON central_operational_alerts(category,next_attempt_at,created_at)
    WHERE status='PENDING';

-- The in-app feed is independent of provider configuration or delivery.
-- Existing feed notices are retained where the caller already creates them.
CREATE FUNCTION enqueue_central_operational_alert(
    p_source TEXT,p_id UUID,p_event TEXT,p_category TEXT,p_permission TEXT,
    p_reference TEXT,p_parameters TEXT[],p_notice BOOLEAN
) RETURNS VOID LANGUAGE plpgsql AS $$
DECLARE inserted UUID;
BEGIN
    INSERT INTO central_operational_alerts(source,entity_id,event,category,permission,reference,parameters)
    VALUES(p_source,p_id,p_event,p_category,p_permission,p_reference,p_parameters)
    ON CONFLICT(source,entity_id,event) DO NOTHING RETURNING id INTO inserted;
    IF inserted IS NOT NULL AND p_notice THEN
        INSERT INTO notifications(user_id,title,body,notification_type,reference_id)
        SELECT u.id,p_event,'Reference: '||p_reference||'. Review the record in Central Admin.',
               'central_operational_alert',p_id::text
        FROM users u JOIN control_center_access c ON c.user_id=u.id
        WHERE u.role='central_admin' AND u.is_active AND c.approved
          AND p_permission=ANY(c.permissions);
    END IF;
END;
$$;

CREATE FUNCTION capture_central_operational_alert() RETURNS TRIGGER LANGUAGE plpgsql AS $$
DECLARE
    n JSONB := to_jsonb(NEW);
    o JSONB;
    entity UUID := (n->>'id')::uuid;
    customer UUID := COALESCE((n->>'customer_id')::uuid,(n->>'requested_by')::uuid);
    plant UUID := (n->>'plant_id')::uuid;
    plant_name TEXT;
    ref TEXT := COALESCE(n->>'order_number',n->>'quotation_number',n->>'request_number',entity::text);
    current_status TEXT := upper(COALESCE(n->>'status',''));
    old_status TEXT;
    category TEXT;
    event_name TEXT;
    permission_name TEXT;
    args TEXT[];
    dashboard_notice BOOLEAN := TRUE;
BEGIN
    -- Reviewer records must never produce live alerts or central operational notices.
    IF EXISTS(SELECT 1 FROM play_review_fixtures f
              WHERE f.user_id=customer OR f.plant_id=plant) THEN
        RETURN NEW;
    END IF;
    SELECT p.name INTO plant_name FROM rmc_plants p WHERE p.id=plant;
    plant_name := COALESCE(NULLIF(plant_name,''),'Unlisted plant - review in dashboard');
    IF TG_OP='UPDATE' THEN
        o := to_jsonb(OLD);
        old_status := upper(COALESCE(o->>'status',''));
        IF old_status=current_status THEN RETURN NEW; END IF;
    END IF;

    CASE TG_TABLE_NAME
    WHEN 'orders' THEN
        permission_name := 'order.view';
        IF current_status='PENDING' AND (TG_OP='INSERT' OR old_status='DRAFT') THEN
            category := 'order'; event_name := 'New customer order';
            args := ARRAY[ref,plant_name,n->>'concrete_grade',n->>'total_quantity_m3','Order received - awaiting plant acceptance'];
        ELSIF TG_OP='UPDATE' AND old_status<>'DRAFT' AND current_status IN
            ('CONFIRMED','REJECTED','CANCELLED','SCHEDULED','IN_PRODUCTION','PRODUCED','DISPATCHED','IN_TRANSIT','DELIVERED','COMPLETED') THEN
            category := 'update'; event_name := 'Order '||current_status;
        END IF;
    WHEN 'plant_order_review_requests' THEN
        permission_name := 'order.view';
        IF TG_OP='INSERT' AND current_status='PENDING_ADMIN_REVIEW' THEN
            category := 'order'; event_name := 'New plant order request'; dashboard_notice := FALSE;
            args := ARRAY[ref,plant_name,n->>'grade',n->>'quantity_m3','Awaiting admin review'];
        ELSIF TG_OP='UPDATE' THEN
            category := 'update'; event_name := 'Plant order request '||current_status;
        END IF;
    WHEN 'customer_provisional_requests' THEN
        permission_name := 'order.view';
        IF TG_OP='INSERT' AND current_status='PENDING_KYC' THEN
            category := 'order'; event_name := 'New provisional order request';
            args := ARRAY[ref,plant_name,n->'snapshot'->>'grade',n->'snapshot'->>'quantity','Nonbinding - KYC pending'];
        ELSIF TG_OP='UPDATE' AND current_status IN ('CONVERTED','CANCELLED','EXPIRED') THEN
            category := 'update'; event_name := 'Provisional request '||current_status;
        END IF;
    WHEN 'customer_quotation_requests' THEN
        permission_name := 'support.view';
        IF TG_OP='INSERT' AND current_status IN ('PENDING','REQUESTED') THEN
            category := 'quotation'; event_name := 'New customer quotation request';
            args := ARRAY[ref,plant_name,n->>'grade',n->>'quantity_m3',n->>'required_date','Awaiting quotation'];
        ELSIF TG_OP='UPDATE' AND current_status IN ('DECLINED','CANCELLED') THEN
            category := 'update'; event_name := 'Quotation request '||current_status;
        END IF;
    WHEN 'rmc_rfq_leads' THEN
        permission_name := 'support.view';
        -- The canonical quotation row already represents registered-plant RFQs.
        IF TG_OP='INSERT' AND current_status='PENDING_SUPPLIER' AND n->>'canonical_request_id' IS NULL THEN
            category := 'quotation'; event_name := 'New unlisted plant quotation request'; dashboard_notice := FALSE;
            args := ARRAY[ref,plant_name,n->>'grade',n->>'quantity_m3',n->>'delivery_date','Awaiting supplier onboarding'];
        ELSIF TG_OP='UPDATE' AND current_status IN ('MATCHED_RECONFIRMATION_REQUIRED','CLOSED') THEN
            category := 'update'; event_name := 'Supplier enquiry '||current_status;
        END IF;
    WHEN 'plant_quotations' THEN
        permission_name := 'support.view';
        IF (TG_OP='INSERT' AND current_status='SENT') OR
           (TG_OP='UPDATE' AND current_status IN ('SENT','ACCEPTED','DECLINED','REJECTED','EXPIRED','ORDER_CREATED')) THEN
            category := 'update'; event_name := 'Plant quotation '||current_status;
        END IF;
    WHEN 'plant_listing_requests' THEN
        permission_name := 'plant_owners.manage';
        IF n->>'source'<>'self_onboarding' THEN RETURN NEW; END IF;
        IF TG_OP='INSERT' AND current_status='PENDING' THEN
            category := 'plant'; event_name := 'New plant onboarding request'; dashboard_notice := FALSE;
            args := ARRAY[ref,COALESCE(NULLIF(n->>'applicant_owner_name',''),'Not provided'),n->>'name'];
        ELSIF TG_OP='UPDATE' AND current_status IN ('APPROVED','REJECTED') THEN
            category := 'update'; event_name := 'Plant onboarding '||current_status;
        END IF;
    WHEN 'plant_owner_registration_requests' THEN
        permission_name := 'plant_owners.manage';
        -- The existing registration worker already sends the approved plant template.
        IF TG_OP='UPDATE' AND current_status IN ('CONTACTED','CLOSED') THEN
            category := 'update'; event_name := 'Plant owner registration '||current_status;
        END IF;
    WHEN 'customer_service_enquiries' THEN
        permission_name := 'support.view';
        IF TG_OP='INSERT' AND current_status='NEW' THEN
            category := 'update'; event_name := 'New service enquiry'; dashboard_notice := FALSE;
        ELSIF TG_OP='UPDATE' THEN
            category := 'update'; event_name := 'Service enquiry '||current_status;
        END IF;
    ELSE
        RETURN NEW;
    END CASE;

    IF category IS NOT NULL THEN
        IF category='update' THEN args := ARRAY[event_name,ref,current_status]; END IF;
        -- Leave sensitive free-text fields, phones, email, site addresses, OTPs and
        -- KYC evidence out of this queue. Normalize body variables for Meta.
        SELECT array_agg(COALESCE(NULLIF(left(btrim(regexp_replace(v,'[[:space:][:cntrl:]]+',' ','g')),180),''),'Not provided') ORDER BY ord)
          INTO args FROM unnest(args) WITH ORDINALITY AS a(v,ord);
        PERFORM enqueue_central_operational_alert(
            TG_TABLE_NAME,entity,event_name,category,permission_name,ref,args,dashboard_notice);
    END IF;
    RETURN NEW;
END;
$$;

CREATE TRIGGER central_alert_orders AFTER INSERT OR UPDATE OF status ON orders
    FOR EACH ROW EXECUTE FUNCTION capture_central_operational_alert();
CREATE TRIGGER central_alert_order_reviews AFTER INSERT OR UPDATE OF status ON plant_order_review_requests
    FOR EACH ROW EXECUTE FUNCTION capture_central_operational_alert();
CREATE TRIGGER central_alert_provisional AFTER INSERT OR UPDATE OF status ON customer_provisional_requests
    FOR EACH ROW EXECUTE FUNCTION capture_central_operational_alert();
CREATE TRIGGER central_alert_quote_requests AFTER INSERT OR UPDATE OF status ON customer_quotation_requests
    FOR EACH ROW EXECUTE FUNCTION capture_central_operational_alert();
CREATE TRIGGER central_alert_rfq_leads AFTER INSERT OR UPDATE OF status ON rmc_rfq_leads
    FOR EACH ROW EXECUTE FUNCTION capture_central_operational_alert();
CREATE TRIGGER central_alert_quotes AFTER INSERT OR UPDATE OF status ON plant_quotations
    FOR EACH ROW EXECUTE FUNCTION capture_central_operational_alert();
CREATE TRIGGER central_alert_plant_listing AFTER INSERT OR UPDATE OF status ON plant_listing_requests
    FOR EACH ROW EXECUTE FUNCTION capture_central_operational_alert();
CREATE TRIGGER central_alert_owner_registration AFTER UPDATE OF status ON plant_owner_registration_requests
    FOR EACH ROW EXECUTE FUNCTION capture_central_operational_alert();
CREATE TRIGGER central_alert_service_enquiries AFTER INSERT OR UPDATE OF status ON customer_service_enquiries
    FOR EACH ROW EXECUTE FUNCTION capture_central_operational_alert();
