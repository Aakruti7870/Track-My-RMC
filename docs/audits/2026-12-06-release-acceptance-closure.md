# TrackMyRMC PR #292 — Release Acceptance Closure Report (2026-12-06)

- **Target Branch / PR:** `integration/production-release-candidate` (PR #292 on `Aakruti7870/Track-My-RMC`)
- **Working Integration Branch:** `fix/mobile-roles-and-release-acceptance` (rebased onto PR #292 baseline `33c114b1944df73fb4186f39c022e0579df3e5bf`)
- **Verification Environment:** Ubuntu WSL (`/home/kbade/projects/Track-My-RMC-rc292`), Rust `1.100.1`, PostgreSQL `16.16` & `18.6`, Node.js `22`, Playwright Chromium `156.0.8078.4`, OpenJDK `17.0.21.1`, Android SDK (`platforms;android-36`, `build-tools;36.0.0`, `ndk;27.1.12297006`), Semgrep CE `1.188.0`, OWASP ZAP `2.17.1`, Trivy `0.77.0`, Gitleaks `8.30.1`, MobSFScan `1.2.0`.

---

## 1. Executive Summary & Local Gate Status

| Gate / Workstream | Status | Evidence & Scope |
|---|---|---|
| Rust formatting, check & Clippy | **PASS** | `cargo fmt --all -- --check`, `cargo check --all-targets`, `cargo clippy -j 2 --all-targets --all-features -- -D warnings` (0 warnings) |
| Backend locked release build | **PASS** | `cargo build -j 2 --locked --release --bin trackmyrmc-backend` (`sha256: d4eca913cc887f506b54f7a65cc10a0c3c91e1372df21496bc179e68c9f62a4d`) |
| PostgreSQL 16 compatibility matrix | **PASS** | Isolated PG `16.16` ephemeral cluster: **25 suites, 392 passed, 0 failed, 0 ignored** (`171` `--lib` unit + `221` integration tests across 24 binaries) |
| PostgreSQL 18 regression matrix | **PASS** | Isolated PG `18.6` ephemeral cluster: **25 suites, 392 passed, 0 failed, 0 ignored** (`171` `--lib` unit + `221` integration tests across 24 binaries) |
| Migration upgrade & rollback rehearsal | **PASS** | Isolated PG 16 & PG 18 clusters: `83` baseline (`<= 20261130010000`) + `11` PR #292 (`20261205030000..20261205040000`) = `94` total, `schema_diff=0`, `synthetic_preserved=1`, `rollback_restored=1` |
| All 11 mobile roles + 2 web roles E2E | **PASS** | `13/13` live browser E2E journeys verified against Rust API + PostgreSQL (`admin` via isolated `plant_admin_browser_fixture.rs` + `verify-plant-admin.mjs`; 10 staged mobile roles via `verify-mobile-roles.mjs`; `central_admin` & `authority` via `verify-control-center.mjs`) |
| Operational module contract audit (20 modules) | **PASS** | Contract fixes & 5 PG regression tests added in `backend/tests/operational_contract_audit_tests.rs` |
| Frontend (`frontend`) quality & E2E gates | **PASS** | `typecheck`, `expo lint` (0 errors), `expo-doctor`, static `check:*`, `17` unit tests, `9` Playwright browser suites |
| Admin Web (`admin-web`) quality & E2E gates | **PASS** | Vite production `build`, `test:qr`, `test:browser` isolation suite, `9/9` harness unit tests (`node --test`) |
| Infrastructure & security unit suites (`ops`) | **PASS** | `ops/tests` (`121` passed) & `ops/security` (`9` passed) |
| Semgrep static security scan | **PASS** | Rules rev `a5ad1714f00c9f7fde980cab0ea1d6dc6d414fd2`: `0` blocking findings (`28` review findings: `11` Rust, `14` JS/TS, `3` Actions after eliminating both `LiveMap.tsx` wildcard `postMessage` hits) |
| OWASP ZAP 2.17.1 local DAST | **PASS (Dev Env Advisories Only)** | Local Rust API + Admin Web + Expo Web static bundle: `High: 0`, `Medium: 2`, `Low: 5`, `Informational: 3` (`285` instances); production Nginx headers & `server_tokens off` verified in `ops/aws-deploy-ec2.sh` + `ops/tests/test_public_security_headers.py` |
| Gitleaks & Trivy IAC scans | **PASS** | Gitleaks (`HEAD` + git history): `0` leaks; Trivy + `verify-isolation.mjs`: `0` HIGH/CRITICAL misconfigurations |
| Cargo & npm dependency audits | **PASS (Documented Exceptions)** | `cargo-audit`: `PASS_WITH_DOCUMENTED_OPTIONAL_RISK` (`RUSTSEC-2023-0071` unselected `rsa`); `admin-web` npm: `0` vulns; `frontend` npm: `0` Critical, `0` High (`glob`/`minimatch` build/dev-only advisories) |
| Android native build, ABI alignment & MobSF | **PASS (Unsigned); Full MobSF Not Available** | Unsigned AAB/APK built, `bundletool` + `zipalign -c -P 16` + 16 KiB ELF alignment + compiled manifest verified, `mobsfscan` source findings triaged; full compiled-artifact MobSF server not locally available (Docker daemon stopped/no image) |

---

## 2. Plant Admin (`admin`) Live Integration & Harness Refactor

To avoid modifying `staging_identities.json` or `backend/examples/mobile_browser_fixture.rs`, an isolated fixture and verification flow was added:

- **Fixture (`backend/examples/plant_admin_browser_fixture.rs`):** Provisions an isolated multi-plant tenant (Plant A assigned to `admin` with scoped grants, Plant B unassigned) plus seed orders, vehicles, and materials.
- **E2E Suite (`admin-web/scripts/verify-plant-admin.mjs`):** Verifies the full live Expo Web -> Rust -> PostgreSQL flow for `admin`:
  - Email OTP + TOTP MFA sign-in
  - Navigation across `/plant-admin`, `/plant-admin/orders` (Plant A `ORD-PA-001` only), `/plant-admin/fleet` (Plant A `MH01PA1001` only), `/plant-admin/operations`, and `/business/inventory` (`OPC 53 Cement` visible, `Other Expenses` hidden)
  - Authorization enforcement: `403` on `/api/ops/plants/{plantA}/expenses` (`GET`/`POST`), `403` on unassigned Plant B endpoints, `403` on `/api/plant-discovery/requests`, and `401`/`403` on Control Center / Authority / Admin routes
  - Session termination: browser logout revokes `/api/me` (`401`/`403`), and a replacement login enforces `401` forced sign-out on the prior token.
- **Shared Harness Refactor:** Extracted reusable helpers (`positiveTimeoutMs`, `buildExpoEnv`, `isDiagnosticLine`, `sanitizeFailureMessage`, `ready`, `killChildTree`, `cleanupChildren`) into `admin-web/scripts/lib/mobile-roles-harness.mjs`, updated `admin-web/scripts/verify-mobile-roles.mjs`, and covered the helpers with `9/9` passing unit tests in `admin-web/scripts/test-verify-mobile-roles-harness.mjs`.

---

## 3. Operational Contract Audit (All 20 `ALL_KEYS` Modules)

### 3.1 Confirmed Defects Fixed & Regression Tested
1. **Plant Profile Update Route (`backend/src/routes/mod.rs`, `backend/src/routes/master_data_routes.rs`)**:
   - Registered `.put(master_data_routes::update_plant_profile)` on `/api/master/plants/:plant_id/profile` (previously returned `405 Method Not Allowed`).
   - Enforces active employee assignment, `rate_cards` View permission for accountants, non-empty trimmed `legal_name`/`billing_address` validation, transactional persistence, and `audit_logs` entry (`plant_profile.update`).
2. **Active Employment Enforcement & Fleet Status Integrity (`backend/src/routes/business_routes.rs`)**:
   - Tightened `ensure_plant_staff_or_owner` to require `removed_at IS NULL AND employment_status = 'ACTIVE'`.
   - Wrapped `update_vehicle_status` in a database transaction checking `rows_affected == 1` with `audit_logs` (`fleet.vehicle.status`).
3. **Atomic Financial & Inventory Transactions (`backend/src/routes/finance_ops_routes.rs`)**:
   - Wrapped `record_plant_expense`, `record_diesel_transaction`, and `record_purchase_receipt` in DB transactions with corresponding `audit_logs` inserts.
   - `record_purchase_receipt` locks `plant_suppliers` (`FOR SHARE`) and `plant_materials` (`FOR UPDATE`), normalizes units (`kg <-> MT/ton`, `litre <-> kL`), atomically increments `current_stock`, records `plant_material_adjustments` (`PURCHASE_RECEIPT:<id>`), and rolls back cleanly on validation or unit mismatch.
4. **HR / Employee Master Authorization Split (`backend/src/routes/hr_routes.rs`, `frontend/app/employee-master.tsx`)**:
   - Switched non-supervisor HR reads from `"payroll"` to `"employee_master"` `Action::View`.
   - Enforced `Action::Edit` (`"employee_master"`) on `update_employee_profile` and `update_employee_salary` (blocking `admin` edits per `role_ceiling` while preserving owner edits and `audit_logs`).
   - Set `can_edit` in `list_employees` to owner-only, validated finite non-negative bounded salary floats, enforced `removed_at IS NULL AND employment_status = 'ACTIVE'` in `get_staff_plant_ids`, and added `"owner"` role alias handling in `frontend/app/employee-master.tsx`.
5. **Owner / Plant-Admin Plant & Module Isolation (`backend/src/routes/owner_routes.rs`)**:
   - Tightened `list_owner_plants`, `get_billing_overview`, and `visible_plant_ids` to require `p.is_active` and `ps.is_active AND ps.removed_at IS NULL AND ps.employment_status = 'ACTIVE'`.
   - Added `admin_permitted_plants` enforcement across `dispatch_queue` (`list_owner_orders`, `approve_order`/`reject_order`), `fleet_availability` (`list_owner_fleet`), `driver_roster` (`list_owner_drivers`), and `billing_ledger` (`owner_invoices`, `get_owner_ledger`).
6. **Challan / Gate Pass Staff Access (`backend/src/routes/customer_routes.rs`, `frontend/app/challan/[id].tsx`)**:
   - Extended `/owner/orders/:id/challan` read authorization and frontend navigation to staff holding `challan_gate_pass` View permission (`dispatcher`, `operator`, `supervisor`, `quality_engineer`, `admin`, `owner`, `plant_owner`).

### 3.2 Documented Contract Scope & Inapplicable Actions Across the 20 Modules
Across the 20 modules defined in `staff_module_permissions::ALL_KEYS` (`dispatch_queue`, `fleet_availability`, `challan_gate_pass`, `material_inventory`, `billing_ledger`, `payroll`, `production_queue`, `quality_register`, `mix_designs`, `diesel_ledger`, `suppliers`, `purchases`, `quotations`, `expenses`, `rate_cards`, `workforce`, `incidents`, `plant_reports`, `driver_roster`, `employee_master`):
- **Approval Authority:** `approve` is `false` in staff `role_ceiling` definitions for operational financial/order/leave/payroll modules because final order, leave, expense, and payroll approvals and manager delegation belong solely to Plant Owner (`plant_owner`/`owner`), except incident `RESPONDING` acknowledgement for `supervisor`.
- **CSV / Report Exports:** Dedicated CSV export contracts apply to `plant_reports` and `payroll`; read-only catalogs (`rate_cards` for non-owners, `workforce` summaries, `challan_gate_pass` view) intentionally omit bulk CSV exports.
- **Segregation of Duties:** Financial writes (`expenses`, `purchases`, `payroll`, `billing_ledger`, `employee_master` salary edits) are strictly isolated from operational/site roles (`dispatcher`, `operator`, `supervisor`, `fleet_manager`, `quality_engineer`, `admin`).

---

## 4. Static & Dynamic Security Disposition

### 4.1 Semgrep CE 1.188.0 (`0` Blocking Findings; All `28` Review Findings Disposed Safe)
Pinned rule revision: `a5ad1714f00c9f7fde980cab0ea1d6dc6d414fd2`.

| Group / Rule ID | File & Line | Severity | Disposition & Technical Rationale |
|---|---|---|---|
| **Rust (`13` rules, `172/172` targets — `11` review findings)** | | | |
| `rust.lang.security.args.args` | `backend/src/main.rs:19` | INFO | CLI entrypoint reads trusted startup arguments only (`std::env::args`); no untrusted command execution. |
| `trackmyrmc-rust-dynamic-sqlx` | `backend/src/routes/control_center_routes.rs:800` | WARNING | Parameterized static SQLx query fragment (`$N` bound arguments; no user string interpolation). |
| `trackmyrmc-rust-dynamic-sqlx` | `backend/src/routes/control_center_routes.rs:810` | WARNING | Parameterized static SQLx query fragment (`$N` bound arguments). |
| `trackmyrmc-rust-dynamic-sqlx` | `backend/src/routes/control_center_routes.rs:895` | WARNING | Parameterized static SQLx query fragment (`$N` bound arguments). |
| `trackmyrmc-rust-dynamic-sqlx` | `backend/src/routes/control_center_routes.rs:941` | WARNING | Parameterized static SQLx query fragment (`$N` bound arguments). |
| `trackmyrmc-rust-dynamic-sqlx` | `backend/src/routes/staff_adaptive_workspace.rs:261` | WARNING | Parameterized static SQLx query fragment (`$N` bound arguments). |
| `trackmyrmc-rust-dynamic-sqlx` | `backend/src/routes/staff_adaptive_workspace.rs:310` | WARNING | Parameterized static SQLx query fragment (`$N` bound arguments). |
| `trackmyrmc-rust-dynamic-sqlx` | `backend/src/routes/staff_adaptive_workspace.rs:325` | WARNING | Parameterized static SQLx query fragment (`$N` bound arguments). |
| `trackmyrmc-rust-dynamic-sqlx` | `backend/src/routes/staff_collections.rs:547` | WARNING | Parameterized static SQLx query fragment (`$N` bound arguments). |
| `trackmyrmc-rust-dynamic-sqlx` | `backend/src/routes/staff_workspace_drafts.rs:193` | WARNING | Parameterized static SQLx query fragment (`$N` bound arguments). |
| `trackmyrmc-rust-dynamic-sqlx` | `backend/tests/rmc_rfq_flow_tests.rs:162` | WARNING | Integration test fixture helper using bound query parameters. |
| **JS/TS (`188` rules, `330/330` targets — `14` review findings)** | | | |
| `javascript.lang.security.audit.detect-non-literal-regexp.detect-non-literal-regexp` | `admin-web/scripts/test-workspace-isolation.mjs:182` | WARNING | Verification script constructing anchored static pattern regex for isolation test assertions. |
| `javascript.lang.security.audit.detect-redos.detect-redos` | `frontend/app/dealer-enquiry.tsx:82` | WARNING | Bounded input validation pattern (`domainPattern`) without nested unbounded backtracking under tested strings. |
| `javascript.lang.security.html-in-template-string.html-in-template-string` | `frontend/app/invoice-editor.tsx:167` | WARNING | Print CSS injection constrained to static allowlisted scale factor (`PRINT_SCALE_FACTORS`: `1`, `0.9`, `0.8`) and doctype-checked server HTML escaped via `invoice_print.rs::esc`. |
| `javascript.lang.security.html-in-template-string.html-in-template-string` | `frontend/app/invoice-editor.tsx:169` | WARNING | Inserts validated print CSS tag before `</head>` on server-escaped HTML (`invoice_print.rs`); preview iframe uses `sandbox="allow-modals"`, popup window clears `win.opener = null`. |
| `javascript.lang.security.audit.path-traversal.path-join-resolve-traversal.path-join-resolve-traversal` | `frontend/plugins/with-play-store-compatibility.js:63` | WARNING | Expo config plugin build-time path resolution under `config.modRequest.platformProjectRoot`. |
| `javascript.lang.security.audit.detect-non-literal-fs-filename.detect-non-literal-fs-filename` | `frontend/plugins/with-play-store-compatibility.js:70` | WARNING | Expo build-time static XML resource write (`network_security_config.xml`). |
| `javascript.lang.security.audit.detect-non-literal-fs-filename.detect-non-literal-fs-filename` | `frontend/plugins/with-play-store-compatibility.js:72` | WARNING | Expo build-time static XML resource write using internal plugin path. |
| `javascript.lang.security.audit.path-traversal.path-join-resolve-traversal.path-join-resolve-traversal` | `frontend/plugins/with-play-store-compatibility.js:72` | WARNING | Expo build-time config plugin fixed project directory join; no user input. |
| `javascript.lang.security.audit.detect-non-literal-regexp.detect-non-literal-regexp` | `frontend/scripts/cmd-guard/vendor/wildcard-match.js:164` *(x2)* | WARNING | Vendored CI/dev command-guard glob matcher (`domainPattern` / escaped wildcards); build/tooling script only. |
| `javascript.lang.security.audit.unsafe-dynamic-method.unsafe-dynamic-method` | `frontend/scripts/test-login-browser.cjs:27` | WARNING | Playwright browser test script invoking Playwright helper lookup; test-only code. |
| `javascript.lang.security.audit.detect-non-literal-regexp.detect-non-literal-regexp` | `frontend/scripts/test-theme-legibility.cjs:20` | WARNING | Automated contrast/legibility test script helper; test-only code. |
| `javascript.lang.security.html-in-template-string.html-in-template-string` | `frontend/src/components/LiveMap.tsx:66` | WARNING | Leaflet/Google Maps `srcDoc` HTML template escapes `<`, `>`, `&`, `\u2028`, `\u2029` (`serializeInlineJson`), validates `event.source === window.parent && event.origin === expectedOrigin` and finite numeric coordinates; wildcard `postMessage(..., "*")` removed. |
| `javascript.lang.security.audit.unsafe-formatstring.unsafe-formatstring` | `frontend/src/utils/storage/storage-base.ts:22` | INFO | Fixed internal diagnostic warning prefix formatting storage adapter key/error context. |
| **GitHub Actions (`13` rules, `6/6` targets — `3` review findings)** | | | |
| `yaml.github-actions.security.audit.unsafe-add-mask-workflow-command.unsafe-add-mask-workflow-command` | `.github/workflows/android-build.yml:179` | WARNING | Masks retrieved secret output using `::add-mask::` in controlled CI environment without untrusted PR expression input. |
| `yaml.github-actions.security.audit.unsafe-add-mask-workflow-command.unsafe-add-mask-workflow-command` | `.github/workflows/backend.yml:117` | WARNING | Masks retrieved secret output using `::add-mask::` in controlled CI environment. |
| `yaml.github-actions.security.audit.unsafe-add-mask-workflow-command.unsafe-add-mask-workflow-command` | `.github/workflows/deploy-aws-production.yml:312` | WARNING | Masks retrieved deployment secret using `::add-mask::` on protected production workflow. |

### 4.2 OWASP ZAP 2.17.1 Local DAST Summary
Executed spider + passive + safe active scan against isolated Rust API (`http://127.0.0.1:8305`), Admin Web (`http://127.0.0.1:4173`), and Expo Web export (`http://127.0.0.1:4174`):
- **Unique Alerts (`285` total instances):** `High: 0`, `Medium: 2`, `Low: 5`, `Informational: 3`.
- **Medium:**
  1. `Content Security Policy (CSP) Header Not Set` (`http://127.0.0.1:4174/login`, CWE-693) — Python static HTTP test server lacks production Nginx/Cloudflare edge CSP headers.
  2. `Missing Anti-clickjacking Header` (`http://127.0.0.1:4173/`, CWE-1021) — Python static HTTP test server lacks production edge `X-Frame-Options` / `frame-ancestors`.
- **Low:** `Server` version header (`127.0.0.1:4173/`), missing `X-Content-Type-Options` (`127.0.0.1:8305/health` on direct backend without edge proxy), `Application Error Disclosure` (`127.0.0.1:8305/api/auth/otp/email/send` returning expected error status when no live `EMAIL_API_KEY` is configured), `Private IP Disclosure` & `Timestamp Disclosure - Unix` (loopback `127.0.0.1:8305` test `EXPO_PUBLIC_API_BASE_URL` baked into the local test bundle).

### 4.3 Dependency & Secret Audits
- **`cargo-audit` (`ops/security/assess-cargo-audit.py`):** `PASS_WITH_DOCUMENTED_OPTIONAL_RISK` (`selected_production_graph_findings: []`, `selected_rsa: false`, `selected_sqlx_mysql: false`). Unselected optional/non-production findings in `Cargo.lock`: `RUSTSEC-2023-0071` (`rsa@0.9.10`, timing sidechannel in unused `sqlx-mysql` path), `RUSTSEC-2026-0543` (`chrono@0.4.45`, unmaintained advisory), and `RUSTSEC-2026-0486` (`rustix@1.1.5`, Linux dev/build tree only, absent from `cargo tree --target x86_64-unknown-linux-gnu --edges normal,build`).
- **`npm audit` (`ops/security/assess-npm-audit.cjs`):** `admin-web` reports `0` vulnerabilities (`all` & `production`); `frontend` reports `0` Critical / `0` High (`16` Moderate, `7` Low in `all`; `16` Moderate, `2` Low in `production`), and `frontend/scripts/check-dependency-safety.cjs` passes across 1,006 lockfile packages. All remaining advisories stem from two build/tooling leaf advisories (`glob` `1251594` Moderate via `@react-native/codegen`/`babel-jest`/`rimraf`; `minimatch` `1251593` Low via `@expo/cli`/`@expo/fingerprint`/`@typescript-eslint/typescript-estree`) requiring semver-major `react-native@0.88.1`/`expo@58.1.1` bumps excluded from RC stability scope.
- **Gitleaks & Trivy:** `0` secrets across `HEAD` and git history; `0` HIGH/CRITICAL IaC misconfigurations.

### 4.4 Post-Audit Security Hardening & Permanent CI Integration
- **Client HTML / `postMessage` / Invoice Hardening:** Removed wildcard `"*"` `postMessage` in `frontend/src/components/LiveMap.tsx`, validated `event.source === window.parent && event.origin === expectedOrigin`, finite coordinate checks, and extended `<`/`>`/`&`/`\u2028`/`\u2029` inline JSON escaping; constrained `frontend/app/invoice-editor.tsx` print scaling to a static allowlist (`PRINT_SCALE_FACTORS`), enforced doctype verification and `win.opener = null`, and expanded `backend/src/routes/invoice_print.rs` escaping unit tests.
- **Production Nginx Proxy Headers (`ops/aws-deploy-ec2.sh` & `ops/tests/test_public_security_headers.py`):** Added `server_tokens off;`, `X-Frame-Options "DENY" always;` on SPA/admin HTML locations, and `X-Content-Type-Options "nosniff" always;` + explicit HSTS on `/api/`, auth locations, and `/health` (`122/122` `ops/tests` passing). Live edge header checks remain pending authorized staging/AWS deployment.
- **Permanent GitHub Actions Integration:** Wired `admin-web/scripts/test-verify-mobile-roles-harness.mjs` into `.github/workflows/backend.yml` and `.github/workflows/frontend.yml`, and wired `admin-web/scripts/verify-plant-admin.mjs` into `.github/workflows/backend.yml` (`postgres: 18`) against a dedicated disposable `trackmyrmc_plant_admin_test` database (`createdb`/`trap dropdb`, `timeout-minutes: 10`).

---

## 5. Android Build, Native ELF Alignment & MobSFScan

- **Artifacts Built (unsigned release, synthetic build-time Maps placeholder stripped cleanly after export; `frontend/android/` removed):**
  - `trackmyrmc-v2.0.39-vc99-unsigned.aab` (`sha256: d29e795cd583b1ef8e18477e0fa2618b67a967c08b69b9d5b4010e63124084be`)
  - `trackmyrmc-v2.0.39-vc99-unsigned.apk` (`sha256: e437639eac76b5d9806241bbc1909c0cfa35ee4571d4f8420b15c9820599899d`)
- **Merged Release Manifest (`manifest-audit.json`):** `com.trackmyrmc.concreteking`, `versionCode=99`, `versionName=2.0.39`, `minSdkVersion=24`, `targetSdkVersion=36`, `allowBackup=false`, `usesCleartextTraffic=false`, `networkSecurityConfig=@xml/network_security_config`, `blockedPermissionsPresent=[]`, verified App Link `https://trackmyrmc.com/kyc/return` (`autoVerify`).
- **16 KiB Page Size Alignment (`check-aab-native-alignment.py`):** Verified 16 KiB ELF `LOAD` alignment across all `46` packaged native `.so` libraries.
- **MobSFScan `1.2.0` (`mobsfscan-android.json`):** Reports `6` `INFO` defense-in-depth notes (`android_certificate_transparency`, `android_prevent_screenshot`, `android_root_detection`, `android_safetynet`, `android_ssl_pinning`, `android_tapjacking`) plus `2` `ERROR` hits (`android_task_hijacking1`, `android_task_hijacking2`) flagged against prebuild `app/src/main/AndroidManifest.xml` assuming default `targetSdk=26`. Confirmed **false positive** on the compiled build because Expo Gradle injects `targetSdkVersion=36` (`>= 29` neutralizes StrandHogg 1.0 & 2.0 at OS level).

---

## 6. External & Environment-Gated Blockers (Not Locally Executable)

The following gates remain blocked outside the local workspace and are **not** claimed as `PASS`:
1. **GitHub Actions Remote Runners (PR #292):** Prior head `33c114b1` check-run `145904762173` failed before runner start due to GitHub Actions billing/spending limit (`"The job was not started because recent account payments have failed or your spending limit needs to be increased"`).
2. **AWS Live Infrastructure, RDS/EC2 Deployment & Prowler:** Requires live AWS IAM credentials, production VPC/RDS/SSM/Secrets Manager access, and live staging edge proxies (`trackmyrmc.com`).
3. **External Live Provider Sandboxes:** Live OTP delivery/webhooks/settlement checks against Meta WhatsApp Cloud API, Resend, DigiLocker, Cashfree, Google Maps production key, and Firebase require live provider credentials.
4. **Google Play Store Release Signing & Physical Device QA:** Signing the AAB requires the Play upload keystore/secrets (`android-build.yml`), followed by Play Console upload and physical Android device testing.
