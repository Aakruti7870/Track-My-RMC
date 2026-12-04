# TrackMyRMC Security Policy

## Supported versions

Security remediation is prioritized for the latest approved production release and release candidate. Older builds should be upgraded to the latest supported release.

## Reporting a vulnerability

Report suspected vulnerabilities privately to an authorized TrackMyRMC administrator using an established, trusted contact channel. Do not open a public issue containing credentials, personal data, or exploitable details. The official website is https://trackmyrmc.com.

Include the affected version, component, a concise description, potential impact, and reproduction steps using synthetic data. Redact credentials, tokens, personal information, and production infrastructure details. A dedicated public security contact and response-time commitments must be established before publishing them.

Do not test live systems without explicit authorization, access other users' data, disrupt availability, or make unauthorized financial transactions. Coordinate disclosure with the maintainers.

## Release security gates

TrackMyRMC uses branch-protected build and regression tests, dependency vulnerability checks (npm audit and RustSec), secret scanning (Gitleaks), infrastructure misconfiguration checks (Trivy), and private-runner static analysis (Semgrep CE).

The private-runner scanner uses an explicitly pinned Semgrep version and community rules revision. See [private static analysis](ops/security/STATIC-ANALYSIS.md) for coverage, thresholds, privacy, and branch-protection setup. Security controls are complementary; a passing scan is not proof of absence of vulnerabilities.

Do not bypass a failed security gate to release. Review findings, remediate confirmed risks, and document any authorized risk acceptance separately. Verify changes against the exact candidate commit.

