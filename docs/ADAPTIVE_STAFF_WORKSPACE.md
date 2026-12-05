# Adaptive staff workspace — owner-approved read-only allocation

Central Admin selects a plant, saves a versioned allocation of up to 20 modules, and explicitly registers any planned email through the existing invitation lifecycle. The Plant Owner reviews the exact draft in Staff Module Access, signs in with existing MFA, and approves it. Central Admin reloads and activates that approved version from a recent MFA session. Existing canonical staff roles, OTP/TOTP, and standard duties remain unchanged.

All 20 module keys have explicit read-only collection contracts. Billing has invoice and ledger views. Payroll displays period-level totals; employee and driver views exclude contact details, documents, credentials and salary profiles. Plant reports show scoped order-status summaries; challans include gate pass status. These views are not substitutes for complete operational screens.

Approvals bind the current owner, draft version, employee and assignment generation, and exact module array. Explicit standard module view denials take precedence; changes to overlapping standard permissions invalidate adaptive approvals. Owner revocation removes active and pending allocations and revokes affected sessions. Lifecycle changes invalidate approvals, and a later rehire or permission restoration cannot silently restore them. Activation and deactivation remain transactional, audited and version-checked.

Cross-role create/edit/approve/export/payment workflows remain intentionally unavailable. They require independent action contracts, owner permissions, segregation-of-duties checks, transaction-level guards and real UI acceptance. No generic role impersonation or global check_role bypass is used. Existing canonical role-specific actions remain available under their existing permission checks.

Release requires PostgreSQL 16/18 regression tests, exact-head CI, owner review/approval and revocation browser journeys, staging OTP/MFA and Android/web acceptance. Do not claim full operational multi-role support until these gates and action contracts are delivered.
