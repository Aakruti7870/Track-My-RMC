# Central operational WhatsApp alerts

## Activation contract
The Meta Cloud API primary sender sends to the configured ordinary WhatsApp Business recipient. Do not migrate the recipient to Cloud API. Preserve existing OTP credentials and existing owner registration delivery history.

The EC2 deploy script explicitly validates and exports the following already-provisioned key groups. Flags default to false:
- ADMIN_ORDER_ALERT_ENABLED / ADMIN_ORDER_ALERT_TO / META_ADMIN_ORDER_TEMPLATE / META_ADMIN_ORDER_TEMPLATE_LOCALE (five body variables: reference, plant, grade, quantity, status).
- ADMIN_QUOTATION_ALERT_ENABLED / ADMIN_QUOTATION_ALERT_TO / META_ADMIN_QUOTATION_TEMPLATE / META_ADMIN_QUOTATION_TEMPLATE_LOCALE (six: reference, plant, grade, quantity, required date, status).
- PLANT_OWNER_ALERT_WORKER_ENABLED / PLANT_OWNER_ALERT_TO / PLANT_OWNER_ALERT_TEMPLATE_NAME / PLANT_OWNER_ALERT_TEMPLATE_LOCALE (three: reference, owner, business). Existing registration worker and new listing alerts use this same template with different source records, never two workers for the same registration.

The existing new-request templates cannot accurately represent a submitted/accepted/rejected quotation, an order status change or non-RMC material enquiry. For those events, the dashboard feed works independently. To enable their WhatsApp delivery, approve a separate Utility English (US) template:
```
TrackMyRMC operational update
Event: {{1}}
Reference: {{2}}
Status: {{3}}
Review the details in Central Admin: https://trackmyrmc.com/admin
```
Use trackmyrmc_admin_event_update as META_ADMIN_UPDATE_TEMPLATE, en_US as META_ADMIN_UPDATE_TEMPLATE_LOCALE, the authorized destination as ADMIN_EVENT_ALERT_TO, and ADMIN_EVENT_ALERT_ENABLED=true only after approval and consent. Do not use new-order/new-quotation text for status transitions.

## Evidence and release
- New persisted events only; no migration backfill. New queue records older than 24h expire rather than sending an unexpected historical burst.
- Existing Plant Owner registration queue is independent and retains its previously recorded state. Review its pending history before enabling.
- New alerts are queued in source transactions and are independent of dashboard and provider availability. Reject duplicate source/event IDs. Exclude Play reviewer identity/plant records, drafts, failed submissions and canonical RFQ/lead duplicates.
- Provider sends occur only in production. Verify actual Utility approval and sender WABA before claiming. Retry definite 429 rejections at most twice; ambiguous transport outcomes require review; Meta acceptance is not handset delivery.
- Signed, sender-scoped Meta webhook updates monotonic delivery states. No contact phones, email, addresses, KYC or financial details in new queue parameters. Respect explicit destination opt-out.
- Test PostgreSQL 16/18, permission isolation, draft exclusion, duplicate/retry cases, browser notification feed, and deploy gate. Then deploy the exact green main SHA. Verify one authorized synthetic/new order, quotation and plant onboarding event; confirm dashboard receipt and Meta delivered status on the destination handset. Do not infer live delivery from CI.
