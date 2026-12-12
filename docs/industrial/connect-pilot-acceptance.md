# Connect commissioning: offline pilot evidence

This branch implements commissioning request approval and a deterministic offline simulator. It is **not** an operational PLC, weighbridge or TallyPrime connector. No physical device has been approved or connected. The simulator uses reserved synthetic identities and emits only `SIMULATED` events. Never insert its output into production records, billing, inventory, customer savings or investor metrics.

Run from repository root:
```sh
python3 ops/industrial/pilot_simulator.py
python3 -m unittest discover -s ops/tests -p 'test_industrial_pilot.py' -v
```
The existing backend CI discovers these tests. The sample includes measured-versus-target material variance in consistent kg/L, gross/tare/net weight, and an accounting preview with posting disabled. All quantities and accounting examples are fabricated test inputs, not customer data. Missing actuals and unit mismatch fail; negative net weight and duplicate synthetic events fail.

## Physical pilot acceptance
- Confirm equipment/OEM-approved interface, model, firmware, read-only permissions and plant owner consent.
- Implement configurable per-plant device profiles, gateway enrollment and credential revocation, durable offline buffering, replay-safe event IDs and authenticated ingestion. Enforce schema and tenant isolation server-side, not through the simulator.
- Reconcile source records to existing batch/load and purchase data using verified identifiers; missing measurements stay unknown.
- Require explicit operator validation against actual weighment and batch reports. No control writes or Tally posting by default.
- Record physical commissioning separately from synthetic results. Record traceable baseline and post-pilot operating cost; no savings claims before validation.
- No production deployment or Android release solely because these offline tests pass.
