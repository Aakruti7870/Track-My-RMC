# Private static analysis for TrackMyRMC

## Why this workflow exists

Hosted CodeQL result processing is unavailable while code scanning is disabled for the current private personal-account repository. Do not make the repository public to run scans. Semgrep Community Edition is an independent, local rule-based scanner, not an equivalent implementation of CodeQL's whole-program analysis.

## Scan configuration

- Scanner: Semgrep CE 1.188.0, installed in a disposable Python environment.
- Public community rules: semgrep/semgrep-rules revision a5ad1714f00c9f7fde980cab0ea1d6dc6d414fd2. Fetch and check the exact commit.
- Rust: upstream Rust security rules and local checks for TLS and JWT validation bypass and dynamic SQLx queries.
- JavaScript/TypeScript: upstream security rules for tracked JS, JSX, TS, TSX and related module files.
- GitHub Actions: upstream GitHub Actions security rules for tracked workflow and composite-action YAML.
- Scan all first-party tracked targets within those extensions, including tests. Exclude vendored SQLx source under backend/vendor/; dependency controls remain separate.
- No Semgrep cloud login, source-code upload, hosted SARIF upload, or telemetry. The job obtains the scanner and public rule data from upstream. Raw diagnostic logs and raw findings are temporary. Only sanitized rule IDs, relative paths, line numbers, severity, confidence and counts are retained as private GitHub artifacts.
- No inline nosemgrep suppressions. Positive and negative synthetic fixtures verify the scanner and a blocking rule per group. Scanner error, missing rules, incomplete target coverage, invalid report, or blocking findings fail the job. Report upload is mandatory.
- Pin third-party GitHub Action references to full immutable SHAs; review updates to the pinned actions and scanner/rules.

## Finding policy

Block on any rule with severity ERROR, HIGH or CRITICAL; designated mandatory security rules; or high/critical impact with medium/high confidence. Other findings are reported for review, not automatically asserted safe. No baseline exclusions or silent blanket suppression. Review all findings, especially dynamic SQL, unsafe Rust, dependency risk, authentication, authorization, cross-tenant isolation, SSRF, and workflow integrity. This policy cannot guarantee detection of every vulnerability; runtime and manual security review remain mandatory.

## Branch protection

The existing seven required build and dependency checks must remain required. After the replacement jobs are verified, the repository owner should add the following check contexts to Protect-Main-Production:

- Semgrep CE (rust)
- Semgrep CE (javascript-typescript)
- Semgrep CE (actions)
- Gitleaks (complete Git history; private results)
- Trivy (high/critical repository misconfigurations)

Do not remove an existing required check or enable bypasses to obtain a green result. Repository-owner approval and settings permissions are necessary for changes to the ruleset.

## Updating

Review and test new rule and scanner versions on a separate PR. Confirm the positive and negative canaries and complete target coverage, inspect the sanitized reports, and fix confirmed vulnerabilities before merging. Keep the repository private and do not deploy from an unverified commit.
