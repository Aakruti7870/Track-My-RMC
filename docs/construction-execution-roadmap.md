# Construction execution roadmap — staged delivery

This branch adds seven offline customer estimators in the existing Free RMC Tools route. It does not create certified quantities, invoices, construction contracts, or production equipment connections. Existing concrete calculation, order, grade guide and checklist paths remain available. Steel, bricks and shuttering estimates open existing material enquiry forms; quantities are not transferred or submitted automatically. Results are estimates, not structural design or statutory records.

## Acceptance and follow-up order

| Stage | Required outcome | Release evidence |
| --- | --- | --- |
| 1 | Civil estimators and existing procurement navigation | Formula regressions, invalid-input checks, role routing, real device and web acceptance |
| 2 | Project-linked calculations and BBS | Reuse project sites, owner-scoped records, approved drawing revisions, explicit access, offline conflicts, BBS review and export |
| 3 | BOQ, rate analysis and Measurement Book | Decimal quantity arithmetic, unit policy, contract revisions, joint approval, locked history, cross-project denial tests |
| 4 | RA and milestone billing | Exact monetary arithmetic, previously billed quantities, no double certification or billing, approved variations, contract-specific recoveries and taxes, separation of duties |
| 5 | Material reconciliation and quality evidence | Verified receipts, source traceability, material balances, exception investigation, independent evidence for ROI |
| 6 | Industrial gateway and intelligence | OEM-approved interfaces, isolated read-only commissioning, replay-safe observations, actual vs synthetic separation, owner acceptance |
| 7 | Customer commercial offering | Pilot retention and willingness to pay, explicit entitlement rules, payment-provider and tax review, app-store policy acceptance |

Related owner-side PRs #302 (industrial intelligence, maintenance, quality passport, investor dashboard) and #303 (pilot variance and customer ROI) must be reviewed against their actual merged SHA before duplicate development. Do not use simulator output as actual savings, quality certification or investor evidence.

No change to the owner subscription, customer charges, payment credentials, authorization, production switches or Android version is authorized by this foundation. Basic estimates remain free. Construction billing must remain separate from plant supplier invoicing, and must not be activated solely because CI passes.

## Test
From frontend: `node --experimental-strip-types --test scripts/test-civil-estimate.mjs`. Frontend CI invokes the same tests. Complete existing required checks and physical Android acceptance before release.
