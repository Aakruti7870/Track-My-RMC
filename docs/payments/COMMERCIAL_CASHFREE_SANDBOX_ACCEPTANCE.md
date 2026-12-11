# Commercial Cashfree integration — sandbox acceptance only

## Scope
TrackMyRMC sells its own prepaid plant software subscriptions and optional digital promotion packages. This is a separate merchant flow from concrete supplier order payments. Commercial prices come from the backend catalog: INR 9,999 / 25,999 / 44,999 / 79,999 for 1 / 3 / 6 / 12 calendar months; promotion prices are unchanged at INR 499 / 899 / 1,499 for 7 / 15 / 30 days. No free commercial subscription, automatic debit, or reviewer payment flow.

This branch adds a real Cashfree sandbox order and reconciliation adapter, a web-only hosted checkout acceptance panel, and a durable test receipt/email queue. It does not activate subscriptions, consume production promotion cycles, issue live invoices, collect actual funds, or configure the merchant account. Existing public registration intake and Android payment restrictions remain unchanged.

## Staging setup (never apply these to production)
- Use a separate staging database with an explicitly designated synthetic active plant and authorized test owner/staff. Never use live plant data or the Play reviewer fixture.
- Configure the existing sandbox credential flags and secrets in the staging secret store: APP_ENV non-production, CASHFREE_SANDBOX_ENABLED=true, CASHFREE_MODE=sandbox, CASHFREE_SANDBOX_CLIENT_ID, CASHFREE_SANDBOX_CLIENT_SECRET.
- Set COMMERCIAL_CASHFREE_SANDBOX_ENABLED=true and COMMERCIAL_CASHFREE_SANDBOX_PLANT_ID to that staging plant UUID.
- For the web-only test build, set EXPO_PUBLIC_COMMERCIAL_CASHFREE_SANDBOX=true. Native implementation renders nothing. Allowlist the HTTPS staging web origin with Cashfree; configure its hosted SDK and applicable CSP. Do not enable this web build flag for production.
- Configure the Cashfree sandbox webhook to the staging origin + /api/payments/cashfree/commercial-sandbox/webhook. Never direct sandbox orders to the production endpoint. Checkout callbacks initiate independent server reconciliation even without webhook delivery.
- Optional receipt delivery: configure COMMERCIAL_CASHFREE_TEST_EMAIL to the controlled test mailbox matching the authorized test payer email, plus the existing Resend API key and verified sender in the staging configuration. Do not send test messages to real customer mailboxes.
- Never put provider secrets in Expo, Git, browser storage, URLs or logs. The only provider host in the new adapter is the sandbox host.

## Contract
GET /api/payments/cashfree/commercial-sandbox/plants/:plant_id returns the authorized test context and recent verified test receipts. POST /api/payments/cashfree/commercial-sandbox/checkout accepts plant_id, SKU, idempotency_key, terms_version and accepted. The client does not supply amount, currency, entitlement or tax. POST /api/payments/cashfree/commercial-sandbox/orders/:id/reconcile is scoped to the payer and current plant membership. Webhooks verify the raw body signature and reconcile directly with Cashfree GET order and GET payments. A matching paid order and exactly one successful matching payment are required. Test receipts are generated atomically with verification, unique by order and provider payment reference. Test email acceptance is not delivery confirmation. A provider expiry remains under review rather than allowing a possibly conflicting new order; a dedicated staging reconciliation/reset procedure is still required.

## Acceptance checklist
- Build Rust and TypeScript; run PostgreSQL migrations, security checks, and existing physical-order / reviewer regression suites.
- Validate test order creation, interruption/reload, two simultaneous staff attempts, duplicate callbacks, wrong signature, wrong currency/amount/SKU, mismatched payment ID, timeout and expiry, repeated verification, and a controlled sandbox receipt email. Verify that no production ledger or entitlements change.
- Confirm native/production builds cannot open the commercial test flow and production API rejects every new checkout even with sandbox flags.
- Verify receipt state/number, test labeling and Resend idempotency. Do not send real invoices from this harness.

## Production release blockers
1. Cashfree live merchant approval for the correct TrackMyRMC legal entity, digital SaaS/promotions, approved website/domain and settlement bank account; separate live credentials, signed webhook verification and provider reconciliation. Do not use another entity's GSTIN.
2. Obtain approved seller legal name/address, tax registration and applicable tax treatment, invoice/receipt numbering and refund/cancellation/chargeback terms. An unregistered seller must not collect GST. A gateway receipt is not a merchant tax invoice. Store approved price, tax and policy-version snapshots at acceptance, and issue merchant invoice/receipt only at legally correct point. Publish reviewed terms, privacy, fulfilment, cancellation/refund and contact information before charging.
3. Google Play billing policy: digital subscriptions and promotions are not physical concrete purchases. Confirm applicable programme eligibility, enrolment, reporting and choice requirements before native checkout. Otherwise keep independent web checkout separate and do not steer users from the Android app contrary to policy.
4. Implement pre-onboarding verified-email restricted session and registration-request binding; no full account before admin approval. On verified payment, send actual merchant receipt/invoice plus payment acknowledgement and 2-hour onboarding target, subject to verification. Repeat login shows status after OTP. Reuse existing email provider and delivery reconciliation with a durable production outbox, not the sandbox worker.
5. Atomic live payment fulfilment: plant-specific verified order and exact payment ID, immutable SKU/amount/currency/consent, subscription starts on initial onboarding approval, existing renewals extend from max(expiry, now), preserve records and in-flight operations, annual-only multi-role eligibility, 7/3/1-day reminders. For promotions reserve cycle slot before checkout across all staff, reject repeated duration, handle refund/late-success races, consume slot once after verified success, preserve paid remaining days, then unlock all three in the next cycle.
6. Run staging acceptance, legal and operational review, CI, physical Android and release verification before enabling any real payment. No live charge, invoice, settlement or email is demonstrated by this PR.

Support: +91 74982 86760 / support@trackmyrmc.com

References:
- https://www.cashfree.com/docs/payments/overview
- https://www.cashfree.com/tnc/
- https://support.google.com/googleplay/android-developer/answer/9858738
- https://support.google.com/googleplay/android-developer/answer/13306652
- https://cbic-gst.gov.in/hindi/CGST-bill-e.html (section 32)
