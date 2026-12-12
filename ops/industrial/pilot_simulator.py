"""Offline industrial pilot contract, synthetic only; no sockets or equipment writes."""
import json
import re
from decimal import Decimal
from uuid import UUID

PLANT = "00000000-0000-4000-8000-000000000001"
DEVICE = "00000000-0000-4000-8000-000000000002"
OBSERVED_AT = "2026-01-01T00:00:00Z"
NUMBER = re.compile(r"(?:0|[1-9][0-9]{0,8})(?:\.[0-9]{1,6})?\Z")


def amount(value):
    if not isinstance(value, str) or not NUMBER.fullmatch(value):
        raise ValueError("Quantity must be a bounded nonnegative decimal string")
    return Decimal(value)


def material_variance(target, observed):
    """Compare matched canonical units; missing actual is not zero."""
    if not isinstance(target, dict) or not isinstance(observed, dict):
        raise ValueError("Expected material maps")
    if not target or set(target) != set(observed):
        raise ValueError("Missing or unexpected material observations")
    result = {}
    for material, expected in sorted(target.items()):
        actual = observed[material]
        if expected["unit"] not in ("kg", "L") or actual["unit"] != expected["unit"]:
            raise ValueError("Incompatible material units")
        planned = amount(expected["quantity"])
        measured = amount(actual["quantity"])
        result[material] = {
            "unit": expected["unit"],
            "target": str(planned),
            "observed": str(measured),
            "delta": str(measured - planned),
            "delta_percent": (
                str(((measured - planned) / planned * 100).quantize(Decimal("0.01")))
                if planned else None
            ),
        }
    return result


def net_weight(gross, tare):
    gross_value, tare_value = amount(gross), amount(tare)
    if gross_value < tare_value:
        raise ValueError("Gross weight cannot be below tare")
    return str(gross_value - tare_value)


def envelope(kind, sequence, payload):
    if kind not in ("batch", "weighbridge", "accounting_preview"):
        raise ValueError("Unknown synthetic event kind")
    if type(sequence) is not int or not 1 <= sequence <= 1000000:
        raise ValueError("Invalid synthetic sequence")
    return {
        "schema_version": 1,
        "source": "SIMULATED",
        "plant_id": PLANT,
        "device_id": DEVICE,
        "event_id": f"simulation:{kind}:{sequence}",
        "observed_at": OBSERVED_AT,
        "kind": kind,
        "payload": payload,
    }


def validate_stream(records):
    """Local replay protection; not a production device authentication mechanism."""
    seen = set()
    for record in records:
        if record.get("source") != "SIMULATED" or record.get("schema_version") != 1:
            raise ValueError("Only synthetic v1 data is accepted")
        if UUID(record["plant_id"]) != UUID(PLANT) or UUID(record["device_id"]) != UUID(DEVICE):
            raise ValueError("Unexpected synthetic identity")
        event_id = record["event_id"]
        if event_id in seen:
            raise ValueError("Duplicate event")
        seen.add(event_id)
    return len(seen)


def sample_events():
    target = {"cement": {"quantity": "300", "unit": "kg"},
              "water": {"quantity": "150", "unit": "L"}}
    actual = {"cement": {"quantity": "303", "unit": "kg"},
              "water": {"quantity": "149", "unit": "L"}}
    return [
        envelope("batch", 1, {"batch_reference": "SYNTHETIC-1", "volume_m3": "1",
                              "variance": material_variance(target, actual)}),
        envelope("weighbridge", 2, {"slip_reference": "SYNTHETIC-2", "unit": "kg",
                                     "gross": "25000", "tare": "10000",
                                     "net": net_weight("25000", "10000")}),
        envelope("accounting_preview", 3, {"reference": "SYNTHETIC-3",
                                            "currency": "INR", "amount_minor": 10000,
                                            "posting_allowed": False}),
    ]


if __name__ == "__main__":
    events = sample_events()
    validate_stream(events)
    print(json.dumps(events, indent=2))
