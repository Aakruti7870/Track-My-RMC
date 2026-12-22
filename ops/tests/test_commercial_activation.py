"""Exercise production configuration validation with synthetic credentials."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


class CommercialActivation(unittest.TestCase):
    def setUp(self):
        self.config = {
            "COMMERCIAL_PAYMENT_PROVIDER": "razorpay",
            "COMMERCIAL_LIVE_MERCHANT_APPROVED": True,
            "COMMERCIAL_LIVE_CHECKOUT_ENABLED": True,
            "COMMERCIAL_REGISTRATION_CHECKOUT_ENABLED": True,
            "COMMERCIAL_LIVE_RECONCILE_ENABLED": True,
            "COMMERCIAL_LIVE_EMAIL_ENABLED": True,
            "COMMERCIAL_LIVE_TAX_MODE": "UNREGISTERED_APPROVED",
            "COMMERCIAL_LIVE_SELLER_NAME": "Fixture",
            "COMMERCIAL_LIVE_SELLER_ADDRESS": "Test Street",
            "EMAIL_API_KEY": "fixture",
            "RAZORPAY_LIVE_ENABLED": True,
            "RAZORPAY_LIVE_RECONCILE_ENABLED": True,
            "RAZORPAY_LIVE_KEY_ID": "rzp_live_" + "fixture",
            "RAZORPAY_LIVE_KEY_SECRET": "x" * 18,
            "RAZORPAY_WEBHOOK_SECRET": "y" * 18,
        }

    def validate(self, **updates):
        deploy = (Path(__file__).resolve().parents[1] / "aws-deploy-ec2.sh").read_text()
        code = deploy.split('TRACKMYRMC_COMMERCIAL_CONFIG="$APP_JSON"', 1)[1]
        code = code.split("\n", 1)[1].split("\nPY\n", 1)[0]
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "app.env"
            run = subprocess.run(
                [sys.executable, "-c", code, str(out)], capture_output=True,
                env={**os.environ, "TRACKMYRMC_COMMERCIAL_CONFIG": json.dumps({**self.config, **updates})},
            )
            return out.read_text() if run.returncode == 0 else None

    def test_checkout_independent_of_staff_policy(self):
        env = self.validate()
        self.assertIn('COMMERCIAL_LIVE_REQUIRE_ANNUAL="false"', env)
        self.assertIn('COMMERCIAL_REGISTRATION_CHECKOUT_ENABLED="true"', env)
        self.assertIn('INDUSTRIAL_READ_ONLY_PILOT_ENABLED="false"', env)
        self.assertIn('INDUSTRIAL_READ_ONLY_PILOT_ENABLED="true"',
                      self.validate(INDUSTRIAL_READ_ONLY_PILOT_ENABLED=True))

    def test_gates(self):
        for key in ("COMMERCIAL_LIVE_CHECKOUT_ENABLED", "COMMERCIAL_LIVE_EMAIL_ENABLED",
                    "COMMERCIAL_LIVE_MERCHANT_APPROVED", "RAZORPAY_LIVE_ENABLED",
                    "COMMERCIAL_LIVE_RECONCILE_ENABLED", "RAZORPAY_LIVE_RECONCILE_ENABLED"):
            with self.subTest(key=key):
                self.assertIsNone(self.validate(**{key: False}))
        self.assertIsNone(self.validate(RAZORPAY_WEBHOOK_SECRET=""))
        self.assertIsNone(self.validate(RAZORPAY_LIVE_REFUNDS_ENABLED=True))
        self.assertIsNotNone(self.validate(RAZORPAY_LIVE_REFUNDS_ENABLED=True,
                                           COMMERCIAL_LIVE_REFUNDS_ENABLED=True))
