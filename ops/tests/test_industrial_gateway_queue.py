import importlib.util
import json
import pathlib
import tempfile
import unittest
import uuid

path = pathlib.Path(__file__).resolve().parents[1] / "industrial" / "gateway_queue.py"
spec = importlib.util.spec_from_file_location("gateway_queue", path)
queue = importlib.util.module_from_spec(spec)
spec.loader.exec_module(queue)


class GatewayQueueTests(unittest.TestCase):
    def test_persistent_idempotency(self):
        with tempfile.TemporaryDirectory() as directory:
            file = pathlib.Path(directory) / "queue.db"
            event = {"event_id": str(uuid.uuid4()), "observed_at": "2026-01-01T00:00:00Z",
                     "payload": {"kind": "batch", "batch_id": None, "materials": []}}
            db = queue.connection(file)
            self.assertTrue(queue.enqueue(db, json.dumps(event)))
            db.close()
            db = queue.connection(file)
            self.assertFalse(queue.enqueue(db, json.dumps(event)))
            event["payload"]["materials"] = [{"code": "cement", "unit": "kg", "quantity": "300"}]
            with self.assertRaises(ValueError):
                queue.enqueue(db, json.dumps(event))
            db.close()

    def test_https_origin_only(self):
        device = str(uuid.uuid4())
        self.assertTrue(queue.endpoint("https://pilot.example.invalid", device).endswith(device + "/events"))
        for url in ("http://example.invalid", "https://user@example.invalid",
                    "https://example.invalid/path", "https://example.invalid?token=x"):
            with self.subTest(url=url), self.assertRaises(ValueError):
                queue.endpoint(url, device)
