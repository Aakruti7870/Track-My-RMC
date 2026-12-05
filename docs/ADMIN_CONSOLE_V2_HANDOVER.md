# Admin Console V2 — phase 1 directory slice

Baseline: c67cd1e2e61eea3255d3aa5fef0f3840cd4aa1f2. Draft only; no merge or deployment. The Emergent prototype uses synthetic browser-local data. Reuse the authenticated CommandCenter and apiClient, never mock personas or synthetic success claims.

## Changes
- backend/src/routes/control_center_routes.rs: existing GET /api/control-center/plants/master adds optional owner=all|assigned|unassigned; literal search includes plant UUID, address, city, actual owner name/email and normalized phone (minimum seven digits). Count and pagination share predicates. Existing GET /api/control-center/plants/:plant_id/master and list use a role-qualified LEFT JOIN, matching unowned semantics. Null owner fields and false owner_active when no valid owner exists. Both still require plant.view and user.view.
- admin-web/src/main.tsx: owner filter, accurate owner status, reset owner filter for exact Place ID lookup.
- backend/tests/integration_security_tests.rs: synthetic database regression for search, owner filter and permission denial. CI required.

## Verified contracts
- POST /api/admin/auth/session uses existing session, no new authentication.
- Plant master list and detail are GET, not generic PATCH routes.
- POST /api/control-center/plant-onboarding/resolve-map expects link, not url.
- POST /api/control-center/plant-onboarding requires owner_name, email, mobile, city, state, pincode, reason and confirmed manual coordinates or Google place_id. Preserve step-up and RFQ_ONLY default.
- POST /api/control-center/assign-plant-owner: owner.assign and step-up, existing active owner only.
- POST /api/control-center/plants/:plant_id/staff/invitations: plant.view, user.view, plant_owners.manage, step-up, existing lifecycle.
- GET/POST /api/control-center/plants/:plant_id/governance: separate intake, trust, visibility. Verification depends on published current evidence.
- Marketing overview, broadcasts, imports, segments and campaign routes already exist. Preserve consent, approval and launch controls. Audit collection already exists at /collections/audit.
- PR #276 is a separate draft for adaptive workspace; read-only cross-role collections, not full cross-role mutations. Do not duplicate it.

## Remaining phase gates
1. Finish authenticated redesign, server contracts, lifecycle, approvals, WhatsApp, marketing, audit, responsive preview and staging acceptance. No mock fallback.
2. After phase 1 and #276 review, extend that model for active role, permitted actions, revocation and role-specific logs; no parallel login.
3. Bulk onboarding needs persistent reviewed queue, bounded concurrency, secure resolver, idempotency, retries and no automatic verification or direct orders. Initial schema requires owner_id NOT NULL; inspect dependent flows before enabling ownerless final registration. Do not invent owner identities.
4. Welcome delivery: existing providers, consent and approved templates, durable outbox or existing job system, unique event/recipient/channel key, independent delivery state and controlled retries. No authentication secrets.

Cloud staging inventory and isolation must be verified before writes. Existing ops/staging docs describe a planned, not rehearsed environment. Synthetic CI is not live staging acceptance. This draft is not phase 1 completion.
