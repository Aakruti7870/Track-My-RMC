# Adaptive operational action coverage

Release verdict **NO-GO**. This inventory describes the existing server contracts and the current action catalog. Operational parity and final release acceptance remain incomplete.

## Existing collection contracts

Every row uses `GET /api/staff/adaptive-workspace/collection/{kind}` through `staff_collections::get_adaptive_collection` and the embedded `StaffCollection` in `frontend/app/adaptive-staff.tsx`. Reads require the matching module in an active workspace with the exact current owner approval, employee assignment, canonical operational staff role and plant scope. An explicit view denial takes precedence. The read queries have no database mutations or independent approval actions. `adaptive_collection_catalog_queries_all_twenty_modules` exercises the query catalog with a populated supplier isolation assertion. Other populated cases and all action-specific acceptance remain to be established where applicable.

| Module key | Collection kind | Existing adaptive write contract | Operational acceptance |
| --- | --- | --- | --- |
| dispatch_queue | dispatch | `dispatch.advance` (`POST /api/staff/adaptive-workspace/dispatch/:order_id/dispatch`) | Verified via `adaptive_inventory_fleet_and_dispatch_require_role_context_grant_and_atomic_checks` |
| fleet_availability | fleet | `fleet.status` (`POST /api/staff/adaptive-workspace/fleet/:vehicle_id/status`) | Verified via `adaptive_inventory_fleet_and_dispatch_require_role_context_grant_and_atomic_checks` |
| challan_gate_pass | challans | None | NOT APPLICABLE (generated atomically on dispatch preparation) |
| material_inventory | inventory | `inventory.adjust` (`POST /api/staff/adaptive-workspace/inventory/:material_id/adjust`) | Verified via `adaptive_inventory_fleet_and_dispatch_require_role_context_grant_and_atomic_checks` |
| billing_ledger | invoices, ledger | None | Read-only in adaptive mode by policy |
| payroll | payroll | None | Read-only in adaptive mode by policy |
| production_queue | production | `production.start`, `production.batch`, `production.complete` | Verified via `adaptive_production_tests` and `staff_collections_tests` |
| quality_register | quality | None | NOT RUN |
| mix_designs | mix-designs | None | NOT RUN |
| diesel_ledger | diesel | None | NOT RUN |
| suppliers | suppliers | None | NOT RUN |
| purchases | purchases | None | NOT RUN |
| quotations | quotations | None | NOT RUN |
| expenses | expenses | None | NOT RUN |
| rate_cards | rate-cards | None | NOT RUN |
| workforce | workforce | None | NOT RUN |
| incidents | incidents | `incidents.acknowledge` | See action below |
| plant_reports | reports | None | NOT RUN |
| driver_roster | driver-roster | None | NOT RUN |
| employee_master | employees | None | NOT RUN |

## Action contracts

| Module | Action ID | Method and route | Domain handler | Grant, role and scope | Approval and separation | UI | PostgreSQL effects | Tests and outcome |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| incidents | `incidents.acknowledge` | `POST /api/staff/adaptive-workspace/incidents/:incident_id/acknowledge` | `supervisor_incidents::acknowledge_impl` | Seven operational staff roles, exact approved action and module, active staff assignment, current signed session, matching incident plant, edit denials prevail | Plant Owner approves the draft, Central Admin activates it. The allowed transition is OPEN to RESPONDING | Embedded incident collection and reason modal | Locks incident and grant rows, updates `driver_sos_alerts`, inserts one audit entry and owner notification | Existing approval/revocation integration test checks activation, wrong-plant denial, stale-session denial, direct canonical-action denial, concurrent idempotency, exactly one audit and one owner notification. Catalog test checks role ceiling. Exact-head CI required |
| production_queue | `production.start` | `POST /api/staff/adaptive-workspace/production/:order_id/start` | `staff_routes::start_production_in_tx` | Exact owner-approved edit action, active Operator context, current session and order plant | Existing customer KYC and confirmed/scheduled state apply. Explicit edit denials take precedence. | Adaptive Production collection action | Locks and transitions the order to in production, moves planned/assigned loads to batching, writes one audit on transition | Integration fixture checks UI discovery, wrong role, wrong plant, KYC denial, concurrency and revocation |
| incidents | `incidents.resolve` | No adaptive route | Existing canonical owner resolution | Excluded from the adaptive catalog | Final resolution remains an owner action | Canonical incident register | No adaptive database effect | INTENTIONALLY FORBIDDEN by the draft validator and catalog |

Standard shortcuts depend on the existing canonical role and plant grants. These shortcuts do not establish adaptive operational parity.

## Verification record

- Consolidated base `b29e2252b3971e42a5fb624d47ae83f707552ff0` contains PRs #279, #280 and #281. [PR #282](https://github.com/Aakruti7870/Track-My-RMC/pull/282)
- Backend CI on the base failed formatting and two legacy fixture tests on PostgreSQL 16 and 18. Both fixtures ran the explicit-action migration while its activation dependency was omitted. [Failed run](https://github.com/Aakruti7870/Track-My-RMC/actions/runs/47505314417)
- Repair HEAD `b394ed9bbbc4ea9aeab5e5e62f10accb6fbfd755` fixes formatting and fixture ordering without editing migration SQL. Local module discovery, frontend typecheck, auth routing, 22 API tests, eight map tests, Admin Web build and QR test passed on that head. [Repair PR](https://github.com/Aakruti7870/Track-My-RMC/pull/283) · [Repair Backend CI](https://github.com/Aakruti7870/Track-My-RMC/actions/runs/47517241570)
- The catalog slice centralizes incident action discovery and eligibility while reusing the existing transaction guard and handler. It introduces no migration and adds no grant. A later slice adds approved default and active operational contexts.
- Full operational action inventory beyond the wired adaptive actions (`incidents.acknowledge`, `production.start`, `production.batch`, `production.complete`, `inventory.adjust`, `fleet.status`, `dispatch.advance`) — e.g. adaptive quality test submission, commercial quotations/billing edits, and owner/admin exclusions — remains read-only in Adaptive Mode by policy until dedicated action contracts are added. Staging providers, device acceptance, and exact-head release acceptance remain unverified.

## Welcome email receipt reconciliation

The Resend callback defaults to disabled. It requires `PLANT_OWNER_WELCOME_RESEND_WEBHOOK_ENABLED=true` and a configured `PLANT_OWNER_WELCOME_RESEND_WEBHOOK_SECRET`. The callback verifies the signature over the raw request, checks the five-minute timestamp window, and records only the event ID, email provider ID, terminal event type and timestamps. It serializes with send-response processing by provider ID, so a receipt that arrives first can still update the eventual accepted message. An older delivery event cannot overwrite a newer bounce. The send API still records provider acceptance separately from delivery. No live provider acceptance, operator retry UI, or large-import job recovery has been verified. [Resend signature contract](https://resend.com/docs/dashboard/webhooks/verify-webhooks-requests)

The Plant Master detail exposes the latest status per channel for the current owner to Central Admin users with the existing owner-management grant. The response includes only channel, state, attempt count and an allowlisted diagnostic. The UI distinguishes provider acceptance from delivery and offers no automatic retry.

## Bulk onboarding preview cancellation

The bounded import flow supports cancelling a reviewed preview under the existing owner-management grant and recent step-up. Cancellation serializes with preview and commit, preserves the result for status lookup, and writes one audit event. Reuploading the same file creates a new review ID after cancellation. The durable large-job worker and eligible-row retry remain open.

## Operational contexts

Central Admin can propose operational roles and a default. The Plant Owner reviews and approves the exact allocation, then Central Admin activates it under the existing step-up policy. Existing allocations have no additional contexts and gain no rights on upgrade. Staff with an approved role list can select an active context for the current session. Refresh retains the selection for the same session and a fresh sign-in uses the approved default. The incident action requires the Supervisor context when a role list is configured. The canonical employment role and existing standard permissions continue to authorize standard routes.

## Compatibility and rollback

The role migration adds empty role lists and null defaults to existing approvals and workspaces. The production migration keeps existing incident grants valid and only accepts production grants with the Operator context. Preserve migration checksums and treat the authorization schema and application as one rollout unit. Before restoring an application that predates operational contexts, revoke and deactivate affected contextual workspaces through the owner and Admin flows and verify active grants are gone. An older application cannot enforce the new incident context restriction. The bulk-cancellation migration changes the digest index used by the preview writer. During a rollback, pause imports until the old binary and a compatible uniqueness schema are restored together. Preserve cancelled histories and committed results in the rollback snapshot.

## Payroll amount and approval hardening

Canonical payroll drafts normalize validated amounts to integer minor units before arithmetic and bind exact PostgreSQL numeric values. The approval transaction rechecks the current active Plant Owner and locks that ownership through commit. The existing accountant and owner role split, closed-period checks and paid-record protections continue to apply. Adaptive payroll actions, broader financial concurrency acceptance and payment-provider acceptance remain open.
