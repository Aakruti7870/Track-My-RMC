# Industrial intelligence and investor evidence v1

## Implemented
- Owner-only plant-scoped read-only demand planning: 28 completed IST calendar days, observed-day average only with at least 14 days of qualifying orders, plus scheduled seven-day order volume.
- Fleet maintenance review signals based on existing driver-reported maintenance history. Two or more maintenance reports in 30 days prompts review; no recorded history is unknown, not proof of failure or service overdue.
- Digital quality passport: recent load references, separate batch ledger and completed record counts, engineer inspection outcomes, legacy and order-only evidence, challan and proof-of-delivery presence. No personal contact or signature material.
- Central Admin overview evidence cards from verified invoiced commercial orders, current paid entitlements, known refunds, unlinked registration receipts, and production ledger. Dedicated web session, system.view + plant.view + payment.view and recent MFA required. No external investor role or public export.

## Limitations and acceptance
This is deterministic decision support, not trained or backtested ML; no sensor telemetry, failure probability or remaining-life estimation. No equipment commands, quality certification, automated accounting, tax or payment activation. Production ledger records can be design-derived. The passport does not certify material quality or delivery acceptance; order-only inspections are not attributed to every load. Results are bounded to 50 active mixers and 30 recent loads. No report is audited revenue, bank settlement, ARR or evidence of funding qualification. The draft PR requires fresh PostgreSQL 16/18, frontend and security CI; test owner tenant isolation and fresh admin MFA, verify report reconciliation and assess query plans using realistic volume.

## Follow-up upgrades
- Secure configurable gateway and independently measured batch/weight data (Connect).
- Forecast backtesting against held-out periods; coverage, error and model version; refuse insufficient data.
- OEM service intervals, approved maintenance schedules and telemetry baselines before predictive maintenance.
- Versioned quality passport export with authorized recipients, source references, corrections and integrity verification.
- Private evidence pack with bank settlement, costs, retention, customer contracts, pilot comparisons and CA/CS-reviewed eligibility. Never publish real customer or financial records to the public repository.
