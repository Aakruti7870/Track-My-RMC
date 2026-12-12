import importlib.util
import pathlib
import unittest

path = pathlib.Path(__file__).resolve().parents[1] / "industrial" / "pilot_simulator.py"
spec = importlib.util.spec_from_file_location("pilot_simulator", path)
sim = importlib.util.module_from_spec(spec)
spec.loader.exec_module(sim)


class PilotSimulatorTests(unittest.TestCase):
    def test_sample_is_deterministic_and_synthetic(self):
        events = sim.sample_events()
        self.assertEqual(events, sim.sample_events())
        self.assertEqual(sim.validate_stream(events), 3)
        self.assertTrue(all(event["source"] == "SIMULATED" for event in events))
        self.assertFalse(events[2]["payload"]["posting_allowed"])
        self.assertEqual(events[0]["payload"]["variance"]["cement"]["delta"], "3")
        self.assertEqual(events[0]["payload"]["variance"]["water"]["delta"], "-1")
        self.assertEqual(events[1]["payload"]["net"], "15000")

    def test_missing_and_mismatched_observation_fail(self):
        target = {"cement": {"quantity": "300", "unit": "kg"}}
        with self.assertRaises(ValueError):
            sim.material_variance(target, {})
        with self.assertRaises(ValueError):
            sim.material_variance(target, {"cement": {"quantity": "300", "unit": "L"}})

    def test_invalid_numbers_and_weights(self):
        for value in ("NaN", "Infinity", "-1", "1e3", "1000000000", 1, True):
            with self.subTest(value=value), self.assertRaises(ValueError):
                sim.amount(value)
        with self.assertRaises(ValueError):
            sim.net_weight("10", "11")

    def test_duplicate_and_live_identity_rejected(self):
        events = sim.sample_events()
        with self.assertRaises(ValueError):
            sim.validate_stream(events + [events[0]])
        with self.assertRaises(ValueError):
            sim.validate_stream([{**events[0], "source": "LIVE"}])
        with self.assertRaises(ValueError):
            sim.validate_stream([{**events[0], "plant_id": "00000000-0000-4000-8000-000000000009"}])
