-- Narrow recovery: restore an existing entitlement only after the complete
-- provider refund list has been independently verified. Never restore after a
-- successful refund, unresolved instruction, dispute, or missing evidence.
CREATE FUNCTION commercial_release_failed_refund_hold(target UUID, checked_refs TEXT[])
RETURNS BOOLEAN LANGUAGE plpgsql AS $$
DECLARE changed INTEGER;
BEGIN
    UPDATE commercial_live_entitlements e SET refund_review=FALSE
    FROM commercial_live_orders o
    WHERE e.order_id=target AND o.id=e.order_id AND o.status='VERIFIED'
      AND e.refund_review AND o.provider_payment_id IS NOT NULL
      AND EXISTS (
          SELECT 1 FROM commercial_refund_requests q
          JOIN commercial_provider_exceptions x
            ON x.kind='REFUND' AND x.provider_id=q.provider_refund_id
           AND x.gateway_order_id=q.gateway_order_id AND x.payment_id=q.payment_id
           AND x.amount_minor=q.amount_minor
          WHERE q.live_order_id=o.id AND q.gateway_order_id=o.gateway_order_id
            AND q.payment_id=o.provider_payment_id
            AND q.status IN ('FAILED','CANCELLED','REJECTED')
            AND x.provider_status IN ('FAILED','CANCELLED','REJECTED')
            AND NOT x.requires_review AND x.provider_id=ANY(checked_refs))
      AND NOT EXISTS (
          SELECT 1 FROM commercial_refund_requests q WHERE q.gateway_order_id=o.gateway_order_id
          AND q.status NOT IN ('DECLINED','FAILED','CANCELLED','REJECTED'))
      AND NOT EXISTS (
          SELECT 1 FROM commercial_provider_exceptions x WHERE x.gateway_order_id=o.gateway_order_id
          AND (x.kind<>'REFUND' OR x.requires_review OR x.payment_id<>o.provider_payment_id
            OR x.provider_status NOT IN ('FAILED','CANCELLED','REJECTED')
            OR NOT (x.provider_id=ANY(checked_refs))))
      AND NOT EXISTS (
          SELECT 1 FROM commercial_live_refunds r WHERE r.order_id=o.id
          AND (r.provider_payment_id<>o.provider_payment_id
            OR r.status NOT IN ('FAILED','CANCELLED')
            OR NOT (r.provider_refund_id=ANY(checked_refs))));
    GET DIAGNOSTICS changed = ROW_COUNT;
    IF changed>0 THEN
        INSERT INTO audit_logs(action,resource_type,resource_id,metadata)
        VALUES('commercial.refund.failed_hold_released','commercial_order',target::text,
               jsonb_build_object('source','verified_provider_reconciliation'));
    END IF;
    RETURN changed>0;
END;
$$;
