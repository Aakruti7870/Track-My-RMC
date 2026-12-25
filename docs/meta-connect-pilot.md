# TrackMyRMC Connect — Independent Tech Provider pilot

Meta app: **1706556151136865**. Confirmed Meta-hosted configuration ID: **1190062010617701** (from Meta dashboard; do not reuse as an SDK configuration until the launch method is validated). Do not use the production app (1128506853558750), its credentials, its OTP phone or its webhook.

## Phase 1: implemented in this PR

- Owner consent and plant ownership checks; one request per plant. Owner withdrawal removes local credentials and signup state.
- Central-admin plant workspace review; existing permissions and recent MFA step-up, audited decisions and optimistic revisions.
- Separate client authorization endpoints for a future Facebook Login for Business Embedded Signup SDK UI. Config and SDK version 4 must be established in Meta; this draft does not implement the browser SDK or hosted-signup callback.
- A unique random 10-minute, single-use signup state tied to the authenticated owner/plant; completion verifies the returned Meta app, both permissions and WABA target IDs, and phone membership from Graph API. Strict grant validation may reject legitimate grants until the exact Meta response is confirmed in test.
- Unique client account and number per plant, encrypted access token at rest (AES-256-GCM; random nonce, authenticated plant/owner/app/asset context). No token is returned to the browser or admin; no sending endpoints use these tokens.
- Feature switches are absent/false by default. Existing OTP, WhatsApp templates, webhook and notifications are untouched.

## API contract (all owner paths require the existing owner session)

| Method | Path | Description |
|---|---|---|
| GET | /api/meta/connect/plants/:plant | Connection status |
| POST | /api/meta/connect/plants/:plant/request | Explicit consent: consent=true, consent_version=meta-connect-pilot-v1 |
| POST | /api/meta/connect/plants/:plant/withdraw | Local disconnect / revoke pilot |
| POST | /api/meta/connect/plants/:plant/start | Issue ephemeral state and SDK app/config IDs (only approved) |
| POST | /api/meta/connect/plants/:plant/complete | state, code, waba_id, phone_number_id from SDK; verify before saving |
| GET | /api/meta/connect/admin/plants/:plant | Admin status |
| POST | /api/meta/connect/admin/plants/:plant/review | action=approve/suspend, revision, reason; requires recent step-up |

No redirect URI is deployed by this PR. Do not enter a guessed redirect URI in Meta or send the hosted signup link to a client yet. The SDK completion endpoint is an authenticated JSON POST, not an OAuth GET callback. Before implementing hosted signup, confirm Meta's actual redirect response and token exchange mechanism for this specific configuration. Never accept a client-provided token directly.

## Secrets (server-side, separate from platform credentials)

- META_CONNECT_PILOT_ENABLED=false
- META_CONNECT_EXCHANGE_ENABLED=false
- META_CONNECT_APP_SECRET (new app only)
- META_CONNECT_CONFIG_ID (the new app's Facebook Login for Business configuration, SDK v4)
- META_CONNECT_GRAPH_VERSION (explicit supported Graph API version, e.g. configured in Meta)
- META_CONNECT_TOKEN_KEY_HEX (independent 32-byte random key hex-encoded; secure secret store; no reuse)

Do not put these secrets in GitHub files or in client builds. Plan key rotation and reauthorization before exposure. Use a dedicated test WABA and number; do not place any customer data in review recordings.

## Before activation / App Review

1. Verify public TrackMyRMC privacy policy includes actual client messaging data use, retention, deletion and revocation; verify app settings, category, icon, and business verification. Do not claim Meta approval from the screenshot alone.
2. Build v4 Embedded Signup browser UI with exact Facebook origin checks and SDK code/state handling. Validate granted scopes and target identifiers on a test WABA. If Meta returns scopes in a different documented shape, adjust deliberately with negative tests. No broadening to unverified client data.
3. A separate signed test-only webhook and correlated receipt are drafted below. Verify the webhook in the isolated review environment; client WABA/number routing, subscriptions and lifecycle are still pending. Never wire it to the existing OTP webhook.
4. The isolated test console described below implements test messaging and fixed demo template creation; configure in a private test environment and record actual message delivery and template creation. Approvals for whatsapp_business_messaging and whatsapp_business_management are required before client rollout. Review is not equivalent to production approval.
5. Add token revocation, ownership-transfer cleanup, key rotation, expiry handling, rate limits, privacy/deletion workflow and tenant-scoped message/template services before sending anything. Test stale ownership, concurrent start/complete, cross-plant WABA/number, expired access, invalid signatures, replay, and rejection by Meta. Local withdrawal and admin suspension erase local credentials; they do not revoke Meta-side grants. Owners must independently revoke the integration in Meta Business Settings.
6. Run formatting, Rust/SQL migration and authorization tests, frontend type checks, security scans and test-environment review. Only then consider enabling pilot; exchange remains independently disabled until SDK verification, review and security gates are met. Deploy only on approval; never copy production OTP credentials.

## Pilot review sequence

Once permitted in test: owner consent → central admin approves → owner authorizes its own WABA in Meta → server validates and encrypts grant → status reflects authorization, not messaging readiness. Nexuusinfra is the intended first client; do not register its production number until ownership, consent and Meta approval are confirmed.

## App Review test console

The user confirmed delivery of a message sent from the Meta dashboard from +1 (555) 647-3430. This is **not** an application-level end-to-end test. The selected configuration is Meta-hosted; the OAuth callback shown in Meta settings is not deployed. Validate the hosted response and app-specific authorization contract before implementing the callback. No redirect or client registration is enabled.

The admin plant workspace now contains an explicitly global App Review test console; there are no real plant actions. Routes:
- GET /api/meta/connect/admin/review-test: whether complete server-side config is present (no credentials).
- POST /api/meta/connect/admin/review-test/execute: confirmed action send_test or create_template; central-admin permission gates, recent MFA step-up, persistent global cooldown per action, audit records, no arbitrary recipient/message/template parameters.
- Both actions verify token app ID, scopes, targeted WABA, access deadlines, and test phone membership/display number via Graph before sending or creating. The console and disabled SDK tenant exchange share a fail-closed requirement: each WhatsApp permission must have an explicit nonempty target list containing only the exact authorized WABA, with no duplicate scope entry. JSON integer IDs and exact decimal strings are accepted; missing, empty, mixed, duplicate-scope or malformed grants are rejected. Meta's [Debug Token reference](https://developers.facebook.com/docs/graph-api/reference/debug_token/) documents integer target IDs and that unrestricted grants may omit them. On 25 Dec 2026 the dedicated app's updated dashboard token was valid, unexpired and included both general scopes, but neither permission had target IDs. This is not sufficient evidence of isolated authorization; no messages or templates were attempted. The local test account and phone IDs must match the dedicated IDs supplied by the app dashboard; the recipient must be a separate canonical E.164 digit string, never the test sender. Local ID matching does not replace provider verification. For the isolated review console only, a `phone_numbers` response must additionally contain exactly one row for the fixed test phone and no next/previous paging links. Missing, malformed, duplicate or extra phone rows and incomplete pages fail closed; the tenant SDK exchange is unchanged. Meta's [Graph API pagination documentation](https://developers.facebook.com/docs/graph-api/results/) explains why a small page does not establish completeness. A single returned row is not independent evidence of provider-wide authorization; the explicit WABA-targeted scope checks still apply. A test-only token may be rejected if its documented grants differ; inspect Meta debug results privately, and never weaken app/WABA binding.
- Dedicated system-user reconciliation (25 Dec 2026): Business Settings shows the dedicated Employee system user assigned only the new Connect app and Test Messaging Account. A private read-only provider preflight confirmed the new app ID, non-expiring system-user token, matching dedicated identity, both WhatsApp scopes, and exact test phone membership. However both granular permission target lists were absent, and Meta's [assigned WhatsApp business accounts edge](https://developers.facebook.com/docs/graph-api/reference/user/assigned_whatsapp_business_accounts/) returned an empty list, total_count=0, and no next page. This is unresolved authorization evidence, not proof of exclusivity. Confirm with Tech Provider onboarding support which documented method establishes the complete assigned Messaging Account/WABA set for this system user. Do not regenerate the token just to retry the same result, grant broader access, weaken the gate, send a message, or create a template on this evidence. Record only redacted results; never share credentials with support. The isolated review instance was stopped after preflight, and temporary secret-read permission removed. No real message, template creation, hosted signup or advanced-access approval has been verified.

Separate server settings (disabled unless explicitly configured in an isolated test environment):
- META_CONNECT_REVIEW_ENABLED=false
- META_CONNECT_REVIEW_TOKEN (temporary access token from the NEW app, never put in chat or repository)
- META_CONNECT_REVIEW_WABA_ID (test Messaging account ID from Meta dashboard)
- META_CONNECT_REVIEW_PHONE_ID (test Phone Number ID from Meta dashboard)
- META_CONNECT_REVIEW_RECIPIENT (one opted-in, verified recipient in E.164 digits without +)
- META_CONNECT_APP_SECRET (new app only)
- META_CONNECT_GRAPH_VERSION (explicit supported API version)

Test console sends only the hello_world template to the configured recipient, or submits a fixed synthetic utility template named trackmyrmc_connect_review_order. Actual template acceptance/approval, receipt, expiry and setup must be verified. If a request times out, check the Meta dashboard before retrying. No production messaging is enabled. Do not publish solely on the basis of successful dashboard test or green CI; demonstrate live software test flow and confirm both permission approvals, client grant isolation, signed webhook and data lifecycle before publish.


## Signed test-message delivery receipts (draft)

- GET /api/meta/connect/review-webhook: Meta's subscribe challenge, with constant-time verification-token comparison. POST at the same isolated path: raw-body HMAC-SHA256 verification using the NEW app's secret before parsing. No client inbound message processing.
- META_CONNECT_REVIEW_WEBHOOK_ENABLED=false (must be explicitly enabled in addition to META_CONNECT_REVIEW_ENABLED in a private test environment).
- META_CONNECT_REVIEW_WEBHOOK_VERIFY_TOKEN: independent, high-entropy secret for this test webhook; do not reuse a platform webhook token. Configure no Meta subscriptions or secrets until separately authorized. Confirm ingress/proxy/access logs do not retain verification query strings, and do not log raw webhook payloads.
- The application records a synthetic attempt UUID before sending, transmits it as biz_opaque_callback_data, and records Meta's returned message ID on acceptance. Only signed message status events for the configured WABA, exact test display/phone number ID, verified test recipient, matching attempt and accepted message ID can count as delivery proof. An immediate webhook can be recorded before the provider responds, but cannot count until the same message ID is accepted. Repeated events are deduplicated. No inbound message text or recipient is stored in the receipt tables.
- GET /api/meta/connect/admin/review-test/receipt/:attempt requires central-admin permissions and valid test settings. It returns the matching accepted message ID and signed status values; only delivered/read qualifies as provider delivery evidence. Reviewers must also record actual device arrival and actual template creation. Receipt access is limited to seven days, with old rows pruned on subsequent test sends; verify the disabled-by-default evidence cleanup worker in the isolated environment before activation.
- Reference: [Meta Webhooks getting started / signature validation](https://developers.facebook.com/docs/graph-api/webhooks/getting-started) and [WhatsApp message status webhook reference](https://developers.facebook.com/documentation/business-messaging/whatsapp/webhooks/reference/messages/status). Verify actual signed status shape and correlation against the dedicated test app before claiming any live proof.

The test-only webhook does not attest client signup, consent, access grants, template approval, or advanced-access permission approval. The Meta-hosted signup callback remains unimplemented pending verified endpoint and authorization semantics. Do not merge, deploy, publish, send live test messages, or alter Meta/AWS settings without explicit approval.

## Local token lifecycle hardening (draft)

- Effective authorization expiry is the earliest nonzero deadline from the verified Graph `debug_token` response: `expires_at` or `data_access_expires_at` when present. Reject expired, malformed, or missing token-expiry values, and reject an already expired grant at the final credential write. Zero denotes no provider deadline; this is not a promise that the grant is irrevocable. Reference: [Meta Debug Token](https://developers.facebook.com/docs/graph-api/reference/debug_token).
- An expired grant is presented as REAUTH_REQUIRED; account and phone IDs are not exposed in the status response. A fresh, explicitly consented owner request first clears that expired local grant and records the automated transition, then starts a new admin review. It does not refresh or silently reuse the old token. Initial migration also removes already expired grants.
- A transactionally coupled database trigger invalidates existing consent, pending signup state and encrypted credentials if plant ownership changes or the plant is deactivated. Restoring a previous owner/active status never restores the old authorization. An append-only local event records the plant, revision and reason without pretending that a user performed the automated transition.
- There is still no tenant messaging path, automated rotation, remote revocation, or client grant subscription. `META_CONNECT_GRANT_EXPIRY_ENABLED=true` opts into a local worker (default off) that checks at most 100 expired grants per five-minute tick, skips locked plant rows, and uses the existing expiry function to remove credentials and append the lifecycle event transactionally. It has no provider calls, and preserves unexpired grants and grants without a reported provider deadline. Verify worker scheduling and backlog handling in the isolated environment before activation. A future token consumer must lock/recheck current tenant ownership, state, effective expiry, and grant validity before every use. Never infer an active grant from local ciphertext alone.
- Owner consent and separate Meta authorization are required again after invalidation. The pilot and all outbound activity remain disabled.
- Meta's [Hosted Embedded Signup documentation](https://developers.facebook.com/documentation/business-messaging/whatsapp/embedded-signup/hosted-es) (updated Oct 27, 2026; directly inspected) establishes that Hosted ES uses a signed `account_update` event `PARTNER_ADDED` with WABA and owner portfolio identifiers, then a server-side business token lookup using the dedicated system token and app-secret proof. It does not document a browser OAuth code callback or a plant/session identifier on the event. The existing SDK completion route is not the Hosted ES flow. Do not match unmatched events by signup timing or a pasted WABA ID.
- The existing isolated Connect review webhook accepts documented PARTNER_ADDED, PARTNER_REMOVED and this app's PARTNER_APP_UNINSTALLED events only when META_CONNECT_HOSTED_WEBHOOK_ENABLED=true **and** META_CONNECT_PILOT_ENABLED=true. Its signature/verification uses the NEW app secret and the same independent Connect verification token; test receipt recording remains separately gated and configured. The unassigned inbox records the numeric customer WABA and portfolio IDs from `waba_info` and provider timestamp, filters old/future events, and deduplicates retries by asset pair, provider timestamp and event kind. Conflicting transitions at the same timestamp are retained, including when delivered out of order. An app-uninstall event must contain the exact new Connect app ID in `waba_info.partner_app_id`; another app, a missing app ID, or malformed asset IDs are rejected. The [documented PARTNER_ADDED example](https://developers.facebook.com/documentation/business-messaging/whatsapp/webhooks/reference/account_update#partner-added) has a different outer entry identifier; it is not used to identify the customer WABA. The signed envelope and nested IDs are validated, but the captured asset pair is not an independently verified plant association. It does not store message content, bind a plant, request a token, subscribe a WABA, register a phone number, or send messages. The inbox prunes old events on future signed hosted events. In the isolated environment, `META_CONNECT_RETENTION_ENABLED=true` opts into an hourly cleanup for both the hosted inbox and review send evidence, including dependent receipts. This worker uses only the Connect tables and can run while webhook and outbound flags are off. It does not handle client token cleanup.
- The separately gated SDK exchange now rejects the confirmed Meta-hosted configuration ID even if the exchange flag is set; the Hosted ES flow cannot be substituted with SDK code completion.
- Next: establish independent ownership verification and administrator-reviewed, tenant-specific linkage before performing Meta's documented fetch-only business-token API call. Verify app, permission scopes, WABA and phone membership, and effective expiry against the dedicated test identity. Do not use the SDK exchange endpoint or configure the existing proposed redirect URL as a substitute for Hosted ES. The actual configured Meta link and live event shape have not been tested.
- Reference: [Meta account_update webhook](https://developers.facebook.com/documentation/business-messaging/whatsapp/webhooks/reference/account_update) for the event fields. The newly captured removal/uninstall evidence is not a local or provider-side revocation operation. A future association/credential consumer must reconcile event ordering and app-specific grant validity, treat conflicting or stale transitions conservatively, and verify the current provider grant before use; no inbox event can create, reactivate, revoke or transfer a plant authorization by itself.

## App Review evidence checklist — isolated environment only

See the [draft privacy and deletion review worksheet](meta-connect-review-privacy-gap.md) for the current source-based inventory and still-unverified public policy, deletion completion and remote revocation acceptance checks. It does not change the existing policy or account deletion workflow.

Reference: [Meta App Review sample submission for solution providers](https://developers.facebook.com/docs/whatsapp/solution-providers/app-review/sample-submission).

| Evidence | Required verification | Current status |
| --- | --- | --- |
| Isolated review environment | Exact app 1706556151136865, separate secrets and test WABA/phone, HTTPS, flags enabled only with approval; no production OTP configuration, no customer data | Prior draft head deployed to isolated AWS; negative HTTPS tests passed, server stopped, credentials failed live preflight. This change requires a separate verified package before testing. |
| Messaging recording | With an authorized reviewer/admin, show the business-facing Connect test console, send the fixed test template to the opted-in test recipient, show actual WhatsApp arrival, refresh signed correlated delivery receipt | Not performed; dashboard-only test acknowledged |
| Management recording | Show the same business-facing test console creation of the fixed synthetic utility template; confirm the new template ID/name and observed status in the dedicated test WABA | Not performed |
| Signup and tenancy | Verify authoritative hosted signup mechanism, current owner/plant consent, exact verified app and scoped grant, cross-tenant deny tests, expiry and revocation handling | Partially implemented; actual hosted enrollment not verified |
| Webhook | Verify signature challenge and receipt using new app only; wrong signature, WABA, phone, recipient and replay tests; confirm ingress and retention; no production webhook changes | Synthetic tests only |
| Review submission | Separate honest recordings with synthetic data, reviewer instructions, current privacy policy and data deletion process; request the two required permissions. Confirm actual advanced-access approval and applicable Tech Provider verification in Meta | Not submitted/verified by this work |
| Publish | All evidence, access approvals, limit and billing prerequisites verified; change control explicitly approved | Not ready |

The test console is intentionally global and only targets a dedicated test identity. Recordings must never expose secrets, access tokens, recipient PII, credentials or real plant data. Do not use an actual client number, send messages, create actual templates, deploy, publish, or change Meta or AWS settings until the specific action is authorized. 
