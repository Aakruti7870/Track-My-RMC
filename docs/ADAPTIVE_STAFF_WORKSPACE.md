# Adaptive staff workspace — Phase 2: read-only multi-role pilot

The existing public login categories, canonical user roles, email OTP/TOTP MFA,
single-session policy, role ceilings, owner module grants, and workforce identity
remain unchanged. No new public role, role picker, or generic authorization bypass.

## Central Admin flow

1. Plant Master → Open an active, approved plant → Staff Configuration.
2. Choose Standard or Multi-role, allocate modules, link employees, save a draft.
3. For a planned work email, save the draft and select Register saved work email.
   Provide the person's full name, an available existing staff role and audit
   reason. Registration and linking commit atomically through the existing
   seven-day pending invitation workflow. This registers the email; it does not
   send a separate invitation email. Employee verifies their approved work email
   and completes existing authenticator MFA to claim the assignment.
4. For read-only activation, allocate only supported modules, link distinct
   verified active staff, save, record the owner's authorization and reason.
   An authorized Central Admin session created within 15 minutes is required.
   If older, sign in again using the existing login; no extra OTP field or role
   is introduced. Activation is transactional and version-checked.
5. The next normal sign-in or session restoration obtains server-owned metadata
   from /me and routes to the adaptive workspace. Standard duties remain
   available, using existing authorization. Attendance remains one employee's
   existing check-in/out. Deactivation restores the original landing route.

## Supported activation scope

Six explicitly allowlisted read-only grants: Dispatch Queue, Production Queue,
Quality Register, Fleet Availability, Material Inventory, Billing & Ledger.
Billing exposes existing invoice and ledger collections. Activate only with
the plant owner's actual authorization, recorded by the Central Admin.
The other fourteen modules can be planned but cannot yet be activated.
Cross-role writes, approvals, payment actions, employee management, driver
personal data and KYC are intentionally NOT granted. Existing role-specific
write access is neither widened nor reduced. A compact workspace does not
replace or remove other standard staff assignments.

The read endpoint checks the current canonical staff identity, exact plant,
assignment generation, active owner, approved listing, verified email, enabled
MFA and module allocation inside the query's plant scope. It emits no mutation
links. Activation/deactivation revokes affected sessions and refresh tokens,
and consumes outstanding MFA challenges. Lifecycle, owner/plant changes and
MFA removal invalidate saved active grants rather than restoring stale access.
Draft changes never silently alter a live allocation.

## Remaining release gates

- Confirm all CI jobs on the exact PR and post-merge commit; verify real
  email/MFA, Android and web in staging before using with real employees.
- Implement explicit endpoint/action authorization for cross-role mutations,
  permissions, segregation of duties and no self-approval. Do not loosen
  canonical role checks globally. Review owner approval provenance and audit.
- Extend the remaining fourteen module contracts and activation support only
  after isolated cross-plant and lifecycle tests. Full operational multi-role
  access is NOT delivered by this pilot.
