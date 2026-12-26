# TrackMyRMC Connect — privacy and deletion review worksheet (draft only)

Scope: independent Tech Provider pilot, Meta app **1706556151136865** and hosted configuration **1190062010617701**. This is an internal preparation document, not the published privacy policy, a compliance certification, or approval to change any Meta settings. The existing platform privacy/deletion pages and production app are unchanged.

## What was verified

- On 25 Dec 2026, the repository's `frontend/app/privacy.tsx` and `frontend/app/privacy_policy.tsx` described current ordering, authentication, operations, permitted data sharing and account deletion. They did not explicitly describe Connect's proposed client-account authorization, Meta grants, hosted lifecycle events or test receipt evidence.
- `frontend/app/account-deletion-public.tsx`, `backend/src/routes/account_deletion.rs` and migration `0013_account_deletion_requests.sql` establish a verified deletion **request** mechanism, not an independently verified Connect-specific deletion completion workflow. Public rendering of the policy and deletion pages was not verified; the public source lookup did not retrieve their contents. Before review, verify the exact externally accessible URLs and the actual end-to-end deletion workflow.
- Meta's [App Review introduction](https://developers.facebook.com/docs/resp-plat-initiatives/app-review/introduction) requires functionality that a reviewer can actually access and test. Its [Facebook Login data deletion guidance](https://developers.facebook.com/docs/facebook-login/overview/v2.1#data-deletion) describes user-facing deletion instructions and a callback. Confirm the exact current requirements for this app's Login for Business / WhatsApp configuration in the developer dashboard; no callback has been registered or verified.

## Data inventory at this draft head

| Local surface | Fields / behavior | Current deletion or retention behavior |
| --- | --- | --- |
| `meta_connect_pilots` | Plant and owner identifiers, consent/revision/status, signup state digest/deadline, WABA and phone-number IDs, encrypted access token and effective deadline | Local withdrawal or suspension clears stored grant and state; ownership transfer/deactivation clears local consent/grant. Owner-account deactivation also clears local state/credentials through a transactional Connect trigger; reactivation cannot restore the previous authorization. Expired grant cleanup requires the gated worker or a new owner request; expired unused SDK state is rejected using wall-clock time and the same worker or the next signup removes/replaces its digest. The draft migration sweeps stale states; foreign-key deletion of the associated plant/user removes the row. Not Meta-side revocation. |
| `meta_connect_lifecycle_events` | Plant, revision, reason, timestamp | Plant foreign key cascades deletion. No independently established global audit/backup retention schedule. |
| `meta_connect_hosted_events` | Customer WABA ID, business-portfolio ID, event kind, provider and receipt timestamps | Unassigned evidence only; no token lookup or automatic tenant binding. Seven-day cleanup is implemented, but scheduled cleanup is disabled by default and must be verified before exposure. A removal/uninstall event is not itself a grant revocation. |
| `meta_connect_review_sends` / receipts | Synthetic attempt ID, fixed test WABA/phone IDs, returned message ID, status and timestamps | Seven-day cleanup with dependent receipt cascade, disabled-by-default scheduled worker; no recipient number or inbound message text is stored in these receipt tables. |
| `meta_connect_review_attempts` and shared audit logs | Per-action cooldown and admin action metadata, including attempted/accepted test action identifiers | Cooldown contains three fixed action keys (send, template creation, read-only verification). Read-only verification audits a fixed outcome code only. Audit and backup retention/deletion must be verified independently; do not promise a seven-day purge of all logs or backups. |
| Isolated review configuration | Dedicated app secret, token, verify token, one opted-in synthetic-test recipient, fixed test IDs | Server-side secrets only, never shown to the browser or committed. Confirm deletion/rotation and access logs through the approved secret-management procedure. |

There is no enabled client messaging, tenant template service, hosted token exchange, or production number registration in this draft. The review console and evidence tables do not attest real customer messages or Meta approvals. The test dashboard delivery is not application E2E.

## Proposed policy topics for owner review (not approved public text)

- Explain that Connect is optional: with a plant owner's explicit consent and a separate Meta authorization, it is intended to let the plant use its own WhatsApp business assets for operational messaging and template management.
- Distinguish TrackMyRMC and Meta's roles; describe the purpose of account/phone IDs, encrypted access credentials, consent/state, eligibility checks, template IDs, signed lifecycle notifications and delivery-status evidence. Do not claim live processing of customer conversations that has not been implemented.
- State the actual access limits, local withdrawal/suspension, how to revoke access using Meta Business Settings, and how to contact the existing privacy support address to request verified deletion. Local withdrawal and remote revocation are distinct operations.
- State actual retention only after verifying scheduled cleanup, audits, backups, remote data, and deletion completion. Do not claim that seven-day evidence cleanup erases all data or that disabling a flag revokes a provider token.
- Before any additional message-content processing is implemented, separately review purposes, minimization, retention and deletion. Update the public policy only after authorized product and policy review.

## Acceptance checks before submitting App Review

1. Confirm the current published privacy URL and user data deletion URL/instructions, authorized owner/contact and exact Meta app requirements. No guessed URL or settings changes.
2. With synthetic data in the approved isolated environment, verify that the authorized owner can withdraw and the new app's ciphertext, state and local grant are cleared. Confirm a separate Meta-side revoke flow and that it cannot affect the existing platform app.
3. Verify owner account deletion **completion**, including disabled/anonymized-but-not-deleted users, not just request creation. Confirm what happens to their plant grant/state, dependent records, unassigned hosted evidence, audit logs and backups. A user-row hard delete cascades its pilot row; the draft now also has explicit local owner-deactivation cleanup. Neither a deletion request nor local deactivation establishes full deletion completion, remote revocation or backup erasure. Verify the actual authorized completion process; do not treat either path as completed deletion.
4. Document and test deletion or lawful retention of the above categories; verify actual worker execution and ingress log redaction. Do not expose secrets or actual client identifiers in screenshots/video.
5. Review the final published wording against independently verified behavior; obtain approval before changing the existing public policy, configuring a callback or submitting the app.

**Status:** Not ready for App Review submission/publishing. The provider's exclusive test-account authorization discrepancy is still unresolved, and actual app-level message delivery, template creation, hosted binding, live signed webhook, tenant grant revocation/deletion, approved accessible privacy/deletion surfaces and Meta Advanced Access have not been verified.
