# Commercial payment release acceptance

Keep public checkout, registration checkout, live refund execution and annual enforcement disabled until all acceptance gates pass. The existing commercial reconciliation switch may remain enabled. Existing concrete-order Cashfree billing is separate.

## Isolated provider acceptance

Use a separate database and a non-production backend with a synthetic active plant, approved listing and verified owner account. Do not copy production customer data or provider secrets. Configure the backend with APP_ENV=staging (or the application's supported non-production environment setting), COMMERCIAL_RAZORPAY_TEST_ENABLED=true, COMMERCIAL_RAZORPAY_TEST_PLANT_ID=<dedicated UUID>, and rotated RAZORPAY_KEY_ID / RAZORPAY_KEY_SECRET from Razorpay Test Mode. Configure the web build EXPO_PUBLIC_COMMERCIAL_RAZORPAY_TEST=true and direct both API URL settings to the isolated backend. Keep production live checkout and annual policy switches off in that runtime. No actual provider key belongs in source control.

1. Open the test-only billing card as the dedicated owner. Select a server-priced package. Use Razorpay's simulated payment details, not a real card or UPI transfer.
2. Confirm exact amount, stable receipt, successful capture, signature verification and independent provider API reconciliation. Close/reopen the checkout and confirm it recovers the same order instead of creating a second charge.
3. In Razorpay Test Mode, locate the verified test payment shown in the card and perform a simulated full refund. Return to the test card and select Verify test refund. Check immutable evidence in commercial_razorpay_test_refund_evidence. No live entitlement, invoice, refund instruction or promotion cycle may be written.
4. In isolated staging, exercise duplicate signed event, tampered signature, unknown event, missing provider binding, provider timeout and replay. Production live webhook code is separately gated; a synthetic signed no-op can confirm signature handling after deployment, but is not proof of actual Razorpay delivery. Use test infrastructure or provider-supported test delivery. Never log secrets or real customer payloads.
5. Record both PostgreSQL CI results, frontend/admin build, security checks, provider evidence and operator acceptance. Do not use a live self-payment as a substitute for Test Mode unless Razorpay expressly permits the real acceptance transaction.

## Operational review

The plant commercial payment workspace provides plant-linked webhook events and dispute reviews. A replay requires current Central Admin permissions, recent step-up authentication, reason, exhausted retry state and a one-hour manual replay cooldown. Replays only recheck provider evidence. Unlinked or registration-only events require separate review; the exhausted SQL view retains those records.

The Orders API lists created, attempted and paid states. Razorpay's documented update endpoint modifies notes, not cancellation. Do not mark an unpaid order cancelled based on browser dismissal, elapsed time or a failed attempt. The same order remains reserved and can recover a missing provider binding through a read-only receipt lookup. Only independently verified complete refund evidence for an unfulfilled plant order can release the slot; it cannot create an invoice or activate access. Registration order closure remains a separate workflow.

Dispute review records provider status, reviewer, reason and disposition; it never changes the provider decision. Evidence submission and disputes requiring provider action must be handled in the provider dashboard. A won dispute does not by itself authorize automatic restoration of access. Successful refunds and finance holds must be resolved under the approved commercial policy.

## Merchant and deployment gates

Confirm TrackMyRMC's exact verified legal seller name, registered address and applicable tax treatment with the merchant and qualified accountant. The current ordinary-invoice profile only supports approved unregistered sellers. Do not enter another entity's GSTIN or represent GST-registered supplies as zero-tax. Publish and approve commercial terms and refund policy; ensure actual email delivery. Explicitly approve the existing persistent annual access rollout and identify affected plants before enabling it.

Merge/deploy only after fresh-head CI and security review. Before enabling real purchases, verify live credential connectivity from the current whitelisted AWS outbound IP, actual signed provider webhook delivery, captured payment evidence, invoice and notification delivery, refund reconciliation, and provider-supported cancellation/late-capture handling. Use a static verified outbound IP for long-term reliability. No new AAB is required for web-only acceptance.
