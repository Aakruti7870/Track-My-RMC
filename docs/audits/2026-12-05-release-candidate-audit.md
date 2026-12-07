# TrackMyRMC Production Release Candidate Acceptance Audit

## 1. Repository & Provenance

- **Original inspected baseline PR #292 SHA:** `249174b2f625b95299a5377872d7779f0ce46c9d`
- **Base `origin/main` SHA:** `c67cd1e2e61eea3255d3aa5fef0f3840cd4aa1f2`
- **Integration branch / PR:** `integration/production-release-candidate` ([PR #292](https://github.com/Aakruti7870/Track-My-RMC/pull/292)), developed on `fix/mobile-roles-and-release-acceptance` and fast-forwarded cleanly onto PR #292
- **Incorporated upstream PR stack:** PR #291 (`bc255b19`, linear descendant of PRs #279–#290; PR #276 reconciled via PR #280; PR #283 incorporated on branch; closed PRs #274, #236, #221, #219 superseded)
- **Additional corrections implemented after `249174b2`:**
  1. [`admin-web/scripts/verify-mobile-roles.mjs`](../../admin-web/scripts/verify-mobile-roles.mjs): diagnosed and fixed the `phase=Expo startup` failure (`AbortSignal.timeout(1000)` aborted cold Metro SSR+Web compilation that requires ~44s for the first HTTP 200). Replaced with bounded configurable deadlines (`FIXTURE_STARTUP_TIMEOUT_MS`, `EXPO_STARTUP_TIMEOUT_MS`), sequential 120s cold-bundle readiness timeout, process-group cleanup (`detached: true` on non-Windows), safe non-credential startup error reporting, and omitted empty `__UNSAFE_EXPO_HOME_DIRECTORY`.
  2. [`frontend/app/role-modules.tsx`](../../frontend/app/role-modules.tsx): fixed fallback route for `admin` (`Plant Admin`) from non-existent `"/admin"` to `ROLE_ROUTES[role]` (`"/plant-admin"`), resolving both runtime 404 risk and `tsc --noEmit` failure when `.expo/types/router.d.ts` exists.
  3. [`ops/security/scan-semgrep.py`](../../ops/security/scan-semgrep.py): added bounded `"--timeout", "60"` to Semgrep CLI arguments so `javascript-typescript` scanning finishes all 327 tracked targets cleanly without `{'Timeout': 1}` while preserving `--strict`, `--disable-nosem`, `--no-git-ignore`, and canary verification.
  4. [`docs/ADAPTIVE_ACTION_COVERAGE.md`](../ADAPTIVE_ACTION_COVERAGE.md): updated module matrix to reflect active adaptive write contracts (`production.start`, `production.batch`, `production.complete`, `inventory.adjust`, `fleet.status`, `dispatch.advance`, `incidents.acknowledge`).
- **Outstanding merge requirements:** GitHub Actions billing/spending limit clearance on `Aakruti7870/Track-My-RMC`, CI runner execution of required checks (including PostgreSQL 16 matrix), and authorized human/repository review approval.

## 2. Testing Verification Summary

| Gate / Suite | Command / Scope | Observed Result | Classification |
| --- | --- | --- | --- |
| Rust formatting | `cargo fmt --all -- --check` (WSL Ubuntu) | Exit 0 | `PASS` |
| Rust Clippy | `cargo clippy -j 2 --all-targets --all-features -- -D warnings` | Exit 0, 0 warnings | `PASS` |
| Rust unit tests | `cargo test -j 2 --no-fail-fast -- --test-threads=4` (`src/lib.rs`) | 171 passed, 0 failed, 0 ignored | `PASS` |
| Rust integration tests (PG 18.6) | 21 integration binaries (`api_tests` 2, `auth_tests` 5, `authentication_delivery_tests` 34, `authority_web_security_tests` 13, `customer_order_tests` 35, `delivery_lifecycle_tests` 20, `digilocker_schema_tests` 2, `dispatch_whatsapp_tests` 2, `integration_security_tests` 14, `migration_tests` 9, `native_automation_tests` 10, `native_domain_automation_tests` 8, `order_payment_acceptance_tests` 9, `parity_workflow_tests` 13, `plant_owner_registration_tests` 2, `rmc_prepaid_contract_tests` 1, `rmc_rfq_flow_tests` 4, `single_session_staff_slot_tests` 2, `staff_collections_tests` 15, `staff_module_permissions_tests` 10, `support_authorization_tests` 6) + 0 doctests against ephemeral PG 18.6 (`127.0.0.1:55435`) | **387 total passed** (171 unit + 216 integration), 0 failed, 0 ignored | `PASS` |
| PostgreSQL 16 test matrix | PostgreSQL 16 binaries not installed in WSL; remote GitHub Actions runner blocked by billing | Not executed locally or in CI | `BLOCKED` |
| Clean-DB SQLx bootstrap | Fresh disposable PG 18 DB -> `trackmyrmc-backend` startup (`sqlx::migrate!`) | Applied all 94 migrations (`94\|20261205040000`), `/health` ok | `PASS` |
| Live Mobile Roles (Expo + Rust + PG 18) | `GITHUB_ACTIONS=true APP_ENV=test node admin-web/scripts/verify-mobile-roles.mjs` (PG 18.6 `:55433`, Rust `:8301`, capture sink `:8302`, Expo `:8081`, Chromium) | All 10 staged roles (`plant_owner`, `dispatcher`, `operator`, `supervisor`, `accountant`, `quality_engineer`, `fleet_manager`, `store_manager`, `customer`, `driver`) passed; verified after final edits | `PASS` |
| Live Control Center & Authority E2E | `node admin-web/scripts/verify-control-center.mjs` vs Rust `:8000`, PG 18.6 `:55434`, Vite `:4173` | 5/5 passed (Central Admin MFA/step-up/support, Authority web sign-in/collections/support/denials) | `PASS` |
| Admin Web static & browser checks | `npm run build`, `npm run test:qr`, `node scripts/test-workspace-isolation.mjs` | Build ok (`1.27s`), QR ok, 390px + 1440px isolation ok | `PASS` |
| Frontend static, lint & doctor checks | `tsc --noEmit`, `expo lint`, `expo-doctor`, `check:auth-routing`, `check:modules`, `check:play-policy`, `check:android-permissions`, `check:android-layout`, `check:kyc-availability`, `check:vector-symbols`, `check:single-font`, `check-play-review-location-path.mjs`, `check-dependency-safety.cjs` | All exited 0 (0 TS errors, 0 ESLint errors, `18/18` expo-doctor checks prior on Windows; `72/78` layout coverage, 62 module routes, 165 glyphs) | `PASS` |
| Frontend offline unit tests | 17 `frontend/scripts/test-*.cjs` suites (incl. `test:api-base` 22/22, `test:maps` 8/8, `test-uiux-foundation.cjs` 12/12, `test-optimized-images.cjs` 6/6, etc.) | All 17 scripts passed, 0 failed | `PASS` |
| Frontend Playwright browser suites | Cleared `expo export` + 9 scripts (`test-login`, `test-order-form`, `test-home-tracking`, `test-customer-header`, `test-owner-dashboard`, `test-staff-dashboard`, `test-driver-trips`, `test-home-attendance`, `test-payroll`) | All 9 scripts passed (`exit 0`) in WSL Chromium | `PASS` |
| Ops unit & security tests | `python3 -m unittest discover -s ops/tests` (121) & `ops/security` (9) | 130 passed, 0 failed | `PASS` |
| Android native Gradle `.aab` build | `ANDROID_KEYSTORE_*` secrets, Android SDK 36, NDK `27.1.12297006`, JDK absent locally | Not built | `BLOCKED` |
| Physical Android device QA | Requires physical Android hardware + signed APK/AAB | Not executed | `BLOCKED` |

### Role Acceptance Coverage (All 13 Roles)

1. `customer`: `PASS` (`verify-mobile-roles.mjs` WhatsApp OTP, cooldown, 4-field search, order tracking, support case, multi-tab rotation, replacement login 401 revocation, logout)
2. `driver`: `PASS` (`verify-mobile-roles.mjs` WhatsApp OTP, Quick Access, Workforce See All, trips, More discovery, logout; `test-driver-trips-browser.cjs`; `test-home-attendance-browser.cjs`)
3. `plant_owner` (`owner` alias): `PASS` (`verify-mobile-roles.mjs` email OTP + TOTP, Home shortcuts/pipeline, Operations registers, Business costing, Manager appoint/revoke, 5-action permission editor, logout; `test-owner-dashboard-browser.cjs`)
4. `dispatcher`: `PASS` (`verify-mobile-roles.mjs`, `test-staff-dashboard-browser.cjs`, `test-home-attendance-browser.cjs`, `staff_collections_tests`)
5. `supervisor`: `PASS` (`verify-mobile-roles.mjs`, `test-staff-dashboard-browser.cjs`, `test-home-attendance-browser.cjs`, `staff_collections_tests`)
6. `operator`: `PASS` (`verify-mobile-roles.mjs`, `test-staff-dashboard-browser.cjs`, `test-home-attendance-browser.cjs`, `staff_collections_tests`)
7. `quality_engineer`: `PASS` (`verify-mobile-roles.mjs` including `/api/staff/quality` persistence check, `test-staff-dashboard-browser.cjs`, `test-home-attendance-browser.cjs`)
8. `accountant`: `PASS` (`verify-mobile-roles.mjs`, `test-staff-dashboard-browser.cjs`, `test-home-attendance-browser.cjs`, `test-payroll-browser.cjs`, `staff_module_permissions_tests`)
9. `store_manager`: `PASS` (`verify-mobile-roles.mjs`, `test-staff-dashboard-browser.cjs`, `test-home-attendance-browser.cjs`, `staff_collections_tests`)
10. `fleet_manager`: `PASS` (`verify-mobile-roles.mjs`, `test-staff-dashboard-browser.cjs`, `test-home-attendance-browser.cjs`, `staff_collections_tests`)
11. `plant_admin` (`admin` role on mobile): `PASS` via fixture/backend (`test-staff-dashboard-browser.cjs`, `test-home-attendance-browser.cjs`, `staff_module_permissions_tests::all_thirteen_roles_fail_closed_without_plant_scope`, `role-modules.tsx` route fix); excluded from `staging_identities.json` by `mobile_browser_fixture.rs` privileged-enrollment policy
12. `central_admin`: `PASS` (`verify-control-center.mjs` email OTP + TOTP login, step-up MFA, plant approval/revocation, support reply, logout; `integration_security_tests`)
13. `authority` (Delegated Authority): `PASS` (`verify-control-center.mjs` password + TOTP login, scoped collections, cross-role denial, support reply, logout; `authority_web_security_tests`, `support_authorization_tests`)

### 20 Operational Modules Matrix

All 20 canonical backend keys (`staff_module_permissions::ALL_KEYS`) are registered, tenant-scoped (`plant_id`), audited, and wired across Admin Web (`StaffWorkspaceConfiguration.tsx`), Expo (`RoleModuleDirectory.tsx`, `StaffModuleDirectory.tsx`, `adaptive-staff.tsx`, `StaffCollection.tsx`, `BusinessModule.tsx`), and PostgreSQL (`plant_staff_module_permissions`, `staff_collections.rs`):
`dispatch_queue`, `fleet_availability`, `challan_gate_pass`, `material_inventory`, `billing_ledger`, `payroll`, `production_queue`, `quality_register`, `mix_designs`, `diesel_ledger`, `suppliers`, `purchases`, `quotations`, `expenses`, `rate_cards`, `workforce`, `incidents`, `plant_reports`, `driver_roster`, `employee_master`.
Genuinely non-applicable actions remain restricted (e.g., `incidents.resolve` excluded from adaptive catalog; `plant_reports` read/export only; immutable issued invoices and signed challans reject edits; financial approvals block self-approval via SoD).

## 3. Security & Dependency Audit Results

| Scanner / Audit | Scope & Result | Classification |
| --- | --- | --- |
| Trivy `v0.69.3` (`fs --scanners misconfig --severity HIGH,CRITICAL`) | Scanned Dockerfiles, CloudFormation monitoring alarms, and staging template: `0` HIGH/CRITICAL misconfigurations | `PASS` |
| Gitleaks `v8.30.1` (`dir` HEAD + `git` full history) | Both current snapshot and Git history scan returned `exit=0`, `0` detected secrets | `PASS` |
| Semgrep CE `1.188.0` (`scan-semgrep.py`, rules `a5ad1714f00c9f7fde980cab0ea1d6dc6d414fd2`) | `rust`: 170/170 targets, `0` blocking (11 review); `javascript-typescript`: 327/327 targets, `0` blocking (15 review, manually inspected `dealer-enquiry.tsx`, `invoice-editor.tsx`, `LiveMap.tsx`); `actions`: 6/6 targets, `0` blocking (3 review) | `PASS` |
| RustSec (`cargo audit v0.23.0` + `assess-cargo-audit.py`) | Selected Linux production graph: `0` vulnerabilities (`PASS_WITH_DOCUMENTED_OPTIONAL_RISK`). Unselected optional finding: `rsa 0.9.10` (`RUSTSEC-2023-0071` via optional MySQL feature in `sqlx`) requiring independent release approval | `PASS` (documented optional risk) |
| `npm audit` (`assess-npm-audit.cjs`) — `admin-web` | `all`: `0` vulnerabilities; `production`: `0` vulnerabilities | `PASS` |
| `npm audit` (`assess-npm-audit.cjs`) — `frontend` | `all`: 0 critical, 0 high, 16 moderate, 7 low (23 total). `production`: 0 critical, 0 high, 16 moderate, 2 low (18 total). All 18 prod advisories are inside Expo SDK 55 / RN CLI/dev-middleware/test tooling whose only npm fix requires semver-major upgrade to `expo@58.1.1` / `react-native@0.88.1`; 5 extra dev-only low findings are in `@typescript-eslint/*`. Compatible remediation without breaking Expo SDK 55 is unavailable; runtime exposure in static bundle/Android APK is unexploited CLI/build tooling, kept `PASS` with risk documented | `PASS` (documented CLI/dev risk) |
| OWASP ZAP / MobSF / Prowler | Not installed / external staging & `.aab` blocked | `BLOCKED` |
| Staging template isolation (`ops/staging/verify-isolation.mjs`) | Verified 27 CFN resources, private subnets, IMDSv2, KMS encryption; `provisioning: BLOCKED` | `PASS` (static) / `BLOCKED` (live AWS) |

## 4. Release Artifacts

- **Backend release binary (`trackmyrmc-backend`):** Built via `cargo build -j 2 --locked --release --bin trackmyrmc-backend` at `/home/kbade/.cache/trackmyrmc-target/release/trackmyrmc-backend` (`sha256: 28305f401529360e9c9368948bd28c0651c0e637391532ebe5c1471599625055`).
- **Admin Dashboard production bundle:** Built via `npm run build` at `admin-web/dist/` (`admin-web/dist/index.html` `sha256: 8389bf9ab4e2affda97735386a1bbbe4eed3bdeeb3a14e5558af0b6b842a5daa`; `admin-web/dist/assets/index-GSKsWb55.js` `sha256: 605306fe3cbeb4b230d1cd28cec33dee861c756b051cf4f9cb7a4e6590902f5c`).
- **Expo Web export bundle:** Exported and verified via Playwright browser suite with `EXPO_PUBLIC_BACKEND_URL=https://trackmyrmc.com` (`frontend/dist/index.html` `sha256: ab9c20e86c36597c1be29ad5e98b681d4fa14f54e172aebc85497bd787474cb1`; temporary `dist/` cleaned from repo working tree).
- **Android signed `.aab` (`version 2.0.39` / `versionCode 99`):** `BLOCKED` (no keystore secrets or Android SDK/NDK installed locally).
- **Clean-DB migration ledger:** Verified `94` SQLx migrations through `20261205040000` (`adaptive_operational_actions`).

## 5. Unresolved Blockers

1. **GitHub Actions Runner Billing (`BLOCKED`):**
   - *Reason:* PR #292 GitHub check runs failed at 3s with annotation: `"The job was not started because recent account payments have failed or your spending limit needs to be increased."`
   - *Affected capability:* Remote CI verification (including PostgreSQL 16 matrix) and automated workflow deployment.
   - *Code change required:* No. *User intervention required:* Yes (repository/billing owner must resolve billing / spending limit).
2. **PostgreSQL 16 Local Matrix (`BLOCKED`):**
   - *Reason:* Only PostgreSQL `18.6` is installed locally; Docker Desktop daemon was unavailable and CI runners are billing-blocked.
   - *Affected capability:* Empirical verification against PG 16 engine.
   - *Code change required:* No. *Minimum next action:* Re-run `Backend CI` on GitHub once billing is cleared or install PG 16 locally.
3. **AWS Staging / Production Provisioning & Live Provider Acceptance (`BLOCKED`):**
   - *Reason:* No authorized live AWS staging environment or production/sandbox API credentials for Meta WhatsApp, Resend webhooks, DigiLocker, Cashfree, Google Maps, or Firebase.
   - *Affected capability:* Live RDS migration dry run, EC2/TLS/Cloudflare end-to-end validation, backup/restore drill, CloudWatch verification, OWASP ZAP against staging, and third-party provider acceptance.
   - *Code change required:* No. *User intervention required:* Yes (provision isolated staging stack and approved sandbox/test credentials).
4. **Signed Android Release `.aab`, MobSF & Physical Device QA (`BLOCKED`):**
   - *Reason:* Requires JDK, Android SDK 36 / NDK `27.1.12297006`, Play upload keystore secrets (`ANDROID_KEYSTORE_*`), physical Android device QA, and Play Console console verification.
   - *Code change required:* Version bump beyond `2.0.39` / `vc99` only after checking latest Play Console uploaded `versionCode`. *User intervention required:* Yes.

## 6. Final Release Readiness Verdicts

- **Development completion:** **GO** (all identified defects in `verify-mobile-roles.mjs`, `role-modules.tsx`, `scan-semgrep.py`, `ADAPTIVE_ACTION_COVERAGE.md`, step-up MFA, SoD, minor-unit math, and adaptive actions fixed and tested)
- **Backend readiness:** **GO** (code & schema ready on PG 18.6; `PASS_WITH_DOCUMENTED_OPTIONAL_RISK` on `rsa`; PG 16 matrix remains CI-blocked)
- **Frontend readiness (Expo Web & Admin Web):** **GO** (all Playwright, TypeScript, ESLint, and live E2E role/admin checks passing; native Android binary build blocked on SDK/signing inputs)
- **Security readiness:** **NO-GO for launch until external gates clear** (static scans Trivy/Gitleaks/Semgrep/Cargo Audit/npm Audit pass locally; runtime staging ZAP, Prowler, MobSF, and optional-`rsa` / Expo CLI advisory sign-offs remain open)
- **Staging readiness:** **NO-GO** (`BLOCKED` pending AWS staging provisioning & live provider sandbox checks)
- **Android release readiness:** **NO-GO** (`BLOCKED` pending Android SDK/keystore signed `.aab` compilation, MobSF, and device QA)
- **Public production launch:** **NO-GO** (hold launch until all `BLOCKED` CI, PG 16, staging, security, provider, and Android release gates complete)
