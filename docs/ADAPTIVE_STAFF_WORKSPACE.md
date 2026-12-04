# Adaptive Staff Workspace — phase 1: planning (not active)
The existing 11 mobile login categories, staff slot lifecycle and authentication stay unchanged.
Central Admin → Plant Master → Open plant record → Staff Configuration supports per-plant draft selection, planned or eligible existing employees, a suggested 1–20-workspace allocation, and manual module assignment. Saving is audited and versioned; duplicate modules and linked identities are rejected. Planned emails do not register accounts. Standard remains the only effective mode. No public login change or new grants are introduced.
 
## Release gates for activation
- Reconcile all existing dedicated-role and combined assignments with atomic reservations, including employee lifecycle and pre-existing module overrides.
- Build an explicit endpoint/action/plant authorization matrix. Existing role ceilings alone are not endpoint permission coverage. Never add a generic multi-role bypass to check_role.
- Implement verified effective workspace metadata, routing after MFA, session restoration, refresh, direct/deep-link guards, and stale policy revocation.
- Reuse existing module UI/components; ensure operation-specific permissions, segregation of duties, no self-approval, immutable audit, attendance/payroll continuity.
- Add a separate activation endpoint, requiring fresh actual step-up, validated current employee and module coverage, version checks, transactional session revocation, and safe rollback.
- Provide onboarding integration after registration and secure Central Admin staff invitations; the current Plant Master is read-only for staff identity management.
- Execute PostgreSQL, Rust, Android/web browser, and production-like acceptance tests for both modes before enabling any live changes.
