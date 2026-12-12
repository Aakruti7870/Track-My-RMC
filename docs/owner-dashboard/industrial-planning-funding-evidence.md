# Industrial planning and funding evidence — acceptance boundaries

## Implemented in this change
- Owner RMC Costing: estimated selling margin and explicitly sourced material-carbon planning.
- Pure deterministic calculations and frontend CI regression tests. No new financial posting, mix-design change or provider activation.
- Read-only aggregate management snapshot in `ops/reporting/funding-evidence.sql`. No customer identity, email, phone, address, invoice snapshot or device credentials in output. Keep generated evidence private.

## Operator acceptance
Run the SQL only on an authorized isolated or read-only database connection:
```sh
psql -X -v ON_ERROR_STOP=1 -f ops/reporting/funding-evidence.sql
```
The connection is operator-supplied through standard PostgreSQL environment/configuration; no production hostname, credential or database name is embedded. A read-only transaction and statement timeout are enforced. Verify schema and results on disposable PostgreSQL 16 and 18 before operational use. Reconcile captured gross, refunds, gateway settlement, bank statements and accounting; do not use this query as audited revenue or ARR. Exclude all demo/test data, not just known Play review fixtures. Do not publish report output in this public repository.

## Funding readiness evidence register (private, external to source control)
| Evidence | Acceptance owner | Release criteria |
|---|---|---|
| Commercial traction | Founder + finance | Signed customer contracts; verified payments, invoices, refunds and settlement reconciled |
| Customer savings | Plant owner + quality/finance | Comparable baseline and post-pilot period; measured quantity and approved costs; signed evidence |
| Industrial integration | Plant owner + OEM/integrator | Approved device/profile, read-only physical pilot and independent batch/weighment comparison |
| Sustainability | Quality/engineering | Factor source, scope, version, units and review; no certified EPD or reduction claim from calculator |
| Corporate eligibility | Founder + CA/CS | Correct legal entity, Udyam and DPIIT where applicable; tax, credit and ownership records |
| Loan application | Founder + lender | Project cost, cash flow, repayment capacity, credit assessment and lender scheme eligibility |
| Equity application | Founder | Cap table, IP ownership, customer cohort, gross margin, actual cash runway and diligence documents |

Official starting points: Startup India, Jan Samarth, CGTMSE, SIDBI, MeitY Startup Hub and Maharashtra State Innovation Society. Verify current scheme windows, entity and promoter eligibility with the official authority/lender before applying. No software feature guarantees funding.

## Next implementation gates
1. Repair and validate Connect commissioning against main; finish authenticated equipment profiles, secure gateway, simulators and physical pilot approval. No control writes or live accounting posting by default.
2. Ingest independently measured actual quantities separately from design-derived inventory movements. Match batch identifiers, timestamps and units; report missing measurements, duplicates and variance; never infer actuals from design values.
3. Validate captured customer payments, invoice/email delivery, refund and settlement reconciliation under approved commercial settings.
4. Build restricted management reporting using reconciled evidence; do not expose private records publicly or grant investors operational/admin permissions.
5. Forecasts and predictive maintenance require sufficient historical observations, held-out validation and human review. Carbon factors require documented scope and provenance.
