# TrackMyRMC Production Release Candidate Audit (2026-12-05)

- **Integration branch:** `integration/production-release-candidate`
- **Base PR head reconciled:** `bc255b19ae5f0c571f96e5b9fc10d157de09f733` (PR #291, linear descendant of PRs #279–#290; PR #276 reconciled in PR #280 `5e718e7a`; PR #283 incorporated on branch; closed PRs #274, #236, #221, #219 superseded)
- **Reference `origin/main` SHA:** `c67cd1e2e61eea3255d3aa5fef0f3840cd4aa1f2`

## 1. Completed Code, Security & Workflow Remediation

1. **CI & Cross-Platform Build Fixes**
   - `.github/workflows/backend.yml` and `.github/workflows/deploy-aws-production.yml`: aligned PostgreSQL container healthcheck to `pg_isready -U trackmyrmc_user -d trackmyrmc_test`.
   - `frontend/package.json`: updated `preinstall` to `node ./scripts/cmd-guard.js --preinstall` for cross-platform `npm ci` execution.
2. **Authentication Step-Up Enforcement & Admin Web MFA Modal**
   - `backend/src/routes/control_center_routes.rs` and `backend/src/routes/staff_routes.rs`: restored `control_center_step_ups` enforcement in `require_recent_step_up_using` and `ensure_authority_review_session`, returning HTTP `403` (`"Recent authenticator verification is required for this action"` / `"Approved Authority review session is required"`) until fresh session-bound TOTP step-up is completed.
   - `admin-web/src/api.ts` and `admin-web/src/main.tsx`: implemented `registerStepUpHandler` and an on-demand `"Confirm administrator MFA"` / `"Verify Authority authenticator"` modal (`#step-up-mfa-code`) that handles HTTP `403` step-up challenges via `/api/control-center/step-up` or `/api/authority/auth/step-up` and retries once (`_stepUpRetried`).
   - Restored strict pre-step-up `403` assertions across `backend/tests/authority_web_security_tests.rs`, `backend/tests/integration_security_tests.rs`, `backend/tests/rmc_rfq_flow_tests.rs`, `backend/tests/staff_collections_tests.rs`, `backend/tests/support_authorization_tests.rs`, `admin-web/scripts/verify-control-center.mjs`, and `admin-web/scripts/test-workspace-isolation.mjs`.
3. **Adaptive Multi-Role Staff Operational Actions**
   - `backend/migrations/20261205040000_adaptive_operational_actions.sql` and `backend/tests/migration_tests.rs`: expanded `adaptive_approval_actions_allowed` and `adaptive_workspace_actions_allowed` constraints (up to 7 actions) with `inventory.adjust` (`material_inventory` + `store_manager`), `fleet.status` (`fleet_availability` + `fleet_manager`), and `dispatch.advance` (`dispatch_queue` + `dispatcher`).
   - `backend/src/services/load_lifecycle.rs`: extracted transactional `advance_in_tx` for shared atomic dispatch checks.
   - `backend/src/routes/staff_adaptive_workspace.rs`, `backend/src/routes/staff_collections.rs`, `backend/src/routes/staff_routes.rs`, and `backend/src/routes/mod.rs`: added transactional action endpoints (`/api/staff/adaptive-workspace/inventory/:material_id/adjust`, `/api/staff/adaptive-workspace/fleet/:vehicle_id/status`, `/api/staff/adaptive-workspace/dispatch/:order_id/dispatch`), collection action wiring, and `staff_collections_tests::adaptive_inventory_fleet_and_dispatch_require_role_context_grant_and_atomic_checks`.
   - `frontend/src/screens/StaffCollection.tsx`, `frontend/app/staff-module-access.tsx`, `admin-web/src/StaffWorkspaceConfiguration.tsx`, and `docs/ADAPTIVE_ACTION_COVERAGE.md`: wired UI action keys, labels, and positive restock reason validation.
4. **Financial Exactness, Cross-Plant Isolation, SoD & CSV Safety**
   - `backend/src/services/payroll_lifecycle.rs`, `frontend/app/workforce-reports.tsx`, and `frontend/scripts/test-payroll-browser.cjs`: preserved quoted/unquoted decimal string inputs without IEEE-754 `Number` coercion; `backend/src/routes/workforce_reports.rs` computes monthly report totals in `i64` paise (`checked_add`) before serialization.
   - `backend/src/routes/master_data_routes.rs`: added `rate_cards` module permission enforcement, finite/non-negative numeric validation, and CSV formula-injection neutralization (`safe_csv_cell`).
   - `backend/src/routes/workforce_routes.rs`: enforced transactional `FOR UPDATE` locking, state transition guards, strict date/decimal validation, `audit_logs`, and Segregation of Duties (blocking self-verification and self-approval of expense claims).
   - `backend/src/routes/finance_ops_routes.rs`: added cross-plant ownership checks for `vehicle_id` (`transit_mixers`), `supplier_id` (`plant_suppliers`), and receipt `lines[*].material_id` (`plant_materials`).
   - Added `backend/tests/staff_module_permissions_tests.rs::cross_plant_and_sod_guards_enforce_expense_rate_cards_and_finance_isolation`.

## 2. Verified Checks (Executed Locally Against Working Tree)

| Suite / Gate | Scope & Method | Observed Result |
| --- | --- | --- |
| `cargo fmt --all -- --check` | Rust workspace formatting (WSL) | PASS (exit 0) |
| `cargo clippy --all-targets --all-features -- -D warnings` | All targets & features (WSL) | PASS (exit 0) |
| `cargo test --no-fail-fast -- --test-threads=4` | 171 unit tests + 216 integration tests across 21 test binaries + 0 doctests vs PostgreSQL 18 (WSL) | **PASS: 387 passed, 0 failed, 0 ignored** |
| `cargo build --locked --release --bin trackmyrmc-backend` | Locked release binary build (WSL) | PASS (exit 0) |
| Clean-DB SQLx Migrations | `trackmyrmc-backend` startup against empty `trackmyrmc_clean_verify` DB | **PASS: `94\|20261205040000`** + `/health` ok |
| `cargo audit` + `ops/security/assess-cargo-audit.py` | Full Rust lockfile & selected Linux PostgreSQL graph | **PASS_WITH_DOCUMENTED_OPTIONAL_RISK** (0 selected production findings; `rsa` `RUSTSEC-2023-0071` unselected optional) |
| `admin-web` build & QR test | `tsc && vite build`, `test-authenticator-qr.mjs` | PASS (exit 0) |
| `admin-web` workspace isolation | `test-workspace-isolation.mjs` (`390px`, `1440px`) | PASS (exit 0) |
| Live Control Center E2E | `verify-control-center.mjs` vs compiled Rust release backend + disposable PostgreSQL + Vite `:4173` | **PASS: 5/5 assertions** (incl. step-up MFA, Central Admin, Authority) |
| `frontend` static & unit guards | `typecheck`, `check:auth-routing`, `check:modules` (62 unique module routes / 11 roles), `check:play-policy` (v2.0.39/vc99), `check:android-permissions`, `check:android-layout` (72/78), `check:kyc-availability`, `check:vector-symbols` (165 glyphs), `check:single-font`, `check-play-review-location-path.mjs`, `check-dependency-safety.cjs`, `test:api-base` (22/22), `test:maps` (8/8) | PASS (exit 0) |
| `frontend` Playwright browser suites | Exported `dist` + 9 suites (`test-login`, `test-order-form`, `test-home-tracking`, `test-customer-header`, `test-owner-dashboard`, `test-staff-dashboard`, `test-driver-trips`, `test-home-attendance`, `test-payroll`) | PASS across all 9 scripts |
| `npm audit` (`ops/security/assess-npm-audit.cjs`) | `frontend` (`all`, `production`) & `admin-web` (`all`, `production`) | PASS (0 high/critical in all scopes; 0 total in `admin-web`) |
| `ops` Python suites | `ops/tests` (121 tests) & `ops/security` (9 tests) | **PASS: 130 passed, 0 failed** |
| Staging template isolation | `node ops/staging/verify-isolation.mjs` | `COMPLETE` (27 static resources; `provisioning: BLOCKED`) |

## 3. Blocked External & Environment Verification Items

The following items cannot be verified without external account billing, cloud/provider access, or a unified Linux Node+Chromium+Postgres+Rust environment, and are explicitly marked **BLOCKED**:

- **GitHub Actions Remote Runners (`BLOCKED`):** Repository Actions jobs on `Aakruti7870/Track-My-RMC` remain blocked by GitHub Actions billing/spending limits until resolved by the repository owner.
- **Full `verify-mobile-roles.mjs` Single-Host E2E (`BLOCKED` locally):** `admin-web/scripts/verify-mobile-roles.mjs` spawns `psql`, `cargo`, `expo start`, and Chromium within one host process; local execution spans Windows Node/Chrome and WSL Rust/PostgreSQL, and remote Actions runners are billing-blocked.
- **AWS Staging / Production Infrastructure (`BLOCKED`):** Isolated staging provisioning, live AWS EC2/RDS migration apply, SSM/Secrets Manager runtime validation, TLS certificate verification, CloudWatch alarms, and backup/restore drills were not executed against live AWS infrastructure.
- **External Live Providers (`BLOCKED`):** End-to-end live acceptance against production/sandbox credentials for Meta WhatsApp Cloud API, Resend webhooks, DigiLocker KYC, Cashfree payments/payouts, Google Maps API, and Firebase Cloud Messaging was not executed.
- **Google Play Release Artifact & Physical Device QA (`BLOCKED`):** Signed Android `.aab` build (`v2.0.39` / `vc99`), hardware device geolocation/camera/background permission QA, and Google Play Console submission require release signing secrets and physical devices.

## 4. Release Disposition

**NO-GO for unverified public production rollout** until the external **BLOCKED** gates above (GitHub Actions billing clearance, `verify-mobile-roles.mjs` CI run, AWS staging provisioning + RDS migration dry run, live provider sandbox acceptance, and signed Android build QA) are executed and signed off. The application codebase, schema migrations, security controls, and test suites on `integration/production-release-candidate` are **code-complete and release-candidate ready**.
