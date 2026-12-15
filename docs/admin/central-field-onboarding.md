# Central Admin field onboarding (APK foundation)

The existing Central Admin web control plane remains the authentication and authorization boundary. The public Expo customer/owner/staff/driver application and its signing/release workflow are unchanged.

- Five field modules, location chooser, native browser geolocation on explicit consent, city geocoding, exact shared Google Maps link resolver, and registered plant distance search (50 km). Google text search is location-biased, not a complete nearby inventory.
- Manual plant creation, owner and staff access use existing audited endpoints. Onboarding approval and TMRMC verification remain separate.
- Invite Plant opens normal WhatsApp after explicit consent and server opt-out checks. The report records up to eight handoff attempts; it cannot verify messages sent, delivered or read. No recipient phone or external provider profile is persisted in the new ledger. A linked Google Place ID uses the same invitation key before and after onboarding. The Meta inbox remains separate.
- Visibility uses existing MFA step-up and audit-reason gates. A linked Google Place ID hold is separate from the registered plant hold. Neither can override eligibility or affect existing operations.
- Plans & Payments lists approved plants with assigned owners, using existing verified commercial payment/reconciliation screens. No new payment link creation, manual activation, paid promotion or entitlement countdown is implemented here.
- Central Admin driver registration/customer conversion needs a dedicated permission-gated, transactionally safe endpoint; do not reuse owner/staff identity or silently delete customer history.

## Release gates / next APK work

Run Rust formatting, PostgreSQL migration and tests, Admin build and browser regression on mobile/tablet/desktop. Exercise actual location permission, Google shared links, WhatsApp handoff, role authorization, opt-out, concurrent invite count and visibility step-up on a non-production fixture. Verify account isolation and provider payment handling. This PR is not a native APK or a production acceptance. A private APK shell must preserve the existing trusted HTTPS control plane, external-navigation allowlist, secure session isolation and independent signing. No public AAB rebuild required for these web/backend changes, subject to existing app API support.
