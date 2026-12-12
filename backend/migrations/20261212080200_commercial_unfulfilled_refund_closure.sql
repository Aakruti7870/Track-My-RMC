-- An order fully refunded before fulfillment can safely release its purchase
-- slot. Never treat a payable Razorpay order or a browser dismissal as final.
ALTER TABLE commercial_live_orders DROP CONSTRAINT commercial_live_orders_status_check;
ALTER TABLE commercial_live_orders ADD CONSTRAINT commercial_live_orders_status_check
    CHECK (status IN ('PENDING','REVIEW','VERIFIED','REFUNDED_UNFULFILLED'));
ALTER TABLE commercial_live_orders DROP CONSTRAINT commercial_live_orders_check;
ALTER TABLE commercial_live_orders ADD CONSTRAINT commercial_live_terminal_payment_identity
    CHECK ((status IN ('VERIFIED','REFUNDED_UNFULFILLED')) =
        (provider_payment_id IS NOT NULL AND verified_at IS NOT NULL));

CREATE FUNCTION commercial_unfulfilled_refund_terminal_guard() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF OLD.status='REFUNDED_UNFULFILLED' AND
        (NEW.status,NEW.provider_payment_id,NEW.verified_at) IS DISTINCT FROM
        (OLD.status,OLD.provider_payment_id,OLD.verified_at) THEN
        RAISE EXCEPTION 'Fully refunded unfulfilled payment is immutable' USING ERRCODE='23514';
    END IF;
    IF NEW.status='REFUNDED_UNFULFILLED' AND OLD.status<>'REFUNDED_UNFULFILLED' THEN
        IF OLD.status NOT IN ('PENDING','REVIEW') OR
            EXISTS(SELECT 1 FROM commercial_live_entitlements e WHERE e.order_id=OLD.id) OR
            EXISTS(SELECT 1 FROM commercial_live_invoices i WHERE i.order_id=OLD.id) OR
            EXISTS(SELECT 1 FROM commercial_live_refunds r WHERE r.order_id=OLD.id
                AND (r.provider_payment_id<>NEW.provider_payment_id OR r.status NOT IN ('SUCCESS','FAILED','CANCELLED'))) OR
            COALESCE((SELECT sum(r.amount_minor) FROM commercial_live_refunds r
                WHERE r.order_id=OLD.id AND r.provider_payment_id=NEW.provider_payment_id
                  AND r.status='SUCCESS'),0)<>OLD.amount_minor OR
            EXISTS(SELECT 1 FROM commercial_provider_exceptions x WHERE x.gateway_order_id=OLD.gateway_order_id
                AND (x.payment_id<>NEW.provider_payment_id OR x.kind='DISPUTE'
                    OR x.provider_status NOT IN ('SUCCESS','FAILED','CANCELLED','REJECTED'))) THEN
            RAISE EXCEPTION 'Complete provider refund evidence required' USING ERRCODE='23514';
        END IF;
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER commercial_unfulfilled_refund_terminal BEFORE UPDATE ON commercial_live_orders
    FOR EACH ROW EXECUTE FUNCTION commercial_unfulfilled_refund_terminal_guard();

CREATE FUNCTION commercial_close_fully_refunded_unfulfilled(target UUID, payment TEXT, checked_refs TEXT[])
RETURNS BOOLEAN LANGUAGE plpgsql AS $$
DECLARE changed INTEGER;
BEGIN
    UPDATE commercial_live_orders o SET status='REFUNDED_UNFULFILLED',
        provider_payment_id=payment,verified_at=clock_timestamp(),
        next_reconcile_at=clock_timestamp()+INTERVAL '1 hour'
    WHERE o.id=target AND o.status IN ('PENDING','REVIEW') AND o.provider_payment_id IS NULL
        AND NOT EXISTS(SELECT 1 FROM commercial_live_entitlements e WHERE e.order_id=o.id)
        AND NOT EXISTS(SELECT 1 FROM commercial_live_invoices i WHERE i.order_id=o.id)
        AND NOT EXISTS(SELECT 1 FROM commercial_live_refunds r WHERE r.order_id=o.id
            AND (r.provider_payment_id<>payment OR r.status NOT IN ('SUCCESS','FAILED','CANCELLED')
                OR NOT (r.provider_refund_id=ANY(checked_refs))))
        AND COALESCE((SELECT sum(r.amount_minor) FROM commercial_live_refunds r WHERE r.order_id=o.id
            AND r.provider_payment_id=payment AND r.status='SUCCESS'),0)=o.amount_minor
        AND NOT EXISTS(SELECT 1 FROM commercial_provider_exceptions x WHERE x.gateway_order_id=o.gateway_order_id
            AND (x.payment_id<>payment OR x.kind='DISPUTE' OR
                x.provider_status NOT IN ('SUCCESS','FAILED','CANCELLED','REJECTED') OR
                NOT (x.provider_id=ANY(checked_refs))))
        AND NOT EXISTS(SELECT 1 FROM commercial_refund_requests q WHERE q.gateway_order_id=o.gateway_order_id
            AND q.status IN ('REQUESTED','SUBMITTING','UNCERTAIN','PENDING'));
    GET DIAGNOSTICS changed = ROW_COUNT;
    IF changed>0 THEN
        INSERT INTO audit_logs(action,resource_type,resource_id,metadata)
        VALUES('commercial.unfulfilled_refund.closed','commercial_order',target::text,
            jsonb_build_object('source','verified_complete_provider_refund'));
    END IF;
    RETURN changed>0;
END;
$$;
