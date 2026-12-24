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
3. Implement isolated signed webhook and WABA/number routing using strictly verified HMAC with the new app secret, subscription lifecycle and idempotency. Never wire it to the existing OTP webhook.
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
- Both actions verify token app ID, scopes, targeted WABA, and test phone membership/display number via Graph before sending or creating. A test-only token may be rejected if its documented grants differ; inspect Meta debug results privately, and never weaken app/WABA binding.

Separate server settings (disabled unless explicitly configured in an isolated test environment):
- META_CONNECT_REVIEW_ENABLED=false
- META_CONNECT_REVIEW_TOKEN (temporary access token from the NEW app, never put in chat or repository)
- META_CONNECT_REVIEW_WABA_ID (test Messaging account ID from Meta dashboard)
- META_CONNECT_REVIEW_PHONE_ID (test Phone Number ID from Meta dashboard)
- META_CONNECT_REVIEW_RECIPIENT (one opted-in, verified recipient in E.164 digits without +)
- META_CONNECT_APP_SECRET (new app only)
- META_CONNECT_GRAPH_VERSION (explicit supported API version)

Test console sends only the hello_world template to the configured recipient, or submits a fixed synthetic utility template named trackmyrmc_connect_review_order. Actual template acceptance/approval, receipt, expiry and setup must be verified. If a request times out, check the Meta dashboard before retrying. No production messaging is enabled. Do not publish solely on the basis of successful dashboard test or green CI; demonstrate live software test flow and confirm both permission approvals, client grant isolation, signed webhook and data lifecycle before publish.
