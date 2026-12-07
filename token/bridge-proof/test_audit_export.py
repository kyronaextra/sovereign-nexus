"""Test the audit export against the integrated local demo."""
import copy
import io
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

from audit_supply import verify_report
from preflight_testnets import NETWORKS, check

DEMO = Path(__file__).with_name("orchestrated-demo.py")


class AuditExportTest(unittest.TestCase):
    def test_saved_round_trip_is_marked_synthetic(self):
        with tempfile.TemporaryDirectory() as d:
            out = Path(d) / "proof.json"
            command = [sys.executable, str(DEMO), "--audit-out", str(out)]
            subprocess.run(command, check=True, capture_output=True, text=True, timeout=15)
            original = out.read_bytes()
            report = json.loads(original)
            self.assertEqual(report["schema"], "jana-bridge-proof/v1")
            self.assertEqual(report["mode"], "local_simulation")
            self.assertIs(report["onchain"], False)
            self.assertEqual(verify_report(report), 7)
            altered = copy.deepcopy(report)
            altered["supply_checkpoints"][3]["tonOutstanding"] = "1"
            with self.assertRaisesRegex(ValueError, "reconciliation"):
                verify_report(altered)
            altered["supply_checkpoints"][3]["tonOutstanding"] = 1.5
            with self.assertRaisesRegex(ValueError, "integer strings"):
                verify_report(altered)
            self.assertEqual(report["final_balances"],
                             {"baseJana": "1000", "tonJana": "0", "inFlightBaseUnits": "0"})
            outward, back = report["transfers"]
            self.assertEqual([e["chain"] for e in outward["audit"]],
                             ["eip155:84532", "eip155:11155111", "tvm:-3"])
            self.assertEqual([e["chain"] for e in back["audit"]],
                             ["tvm:-3", "eip155:11155111", "eip155:84532"])
            for transfer in (outward, back):
                self.assertEqual(transfer["state"], "settled_local")
                for event in transfer["audit"]:
                    self.assertIs(event["synthetic"], True)
                    self.assertRegex(event["tx_hash"], r"^[0-9a-f]{64}$")
            err = subprocess.run(command, capture_output=True, text=True, timeout=15)
            self.assertNotEqual(err.returncode, 0)
            self.assertIn("not overwritten", err.stderr)
            self.assertEqual(out.read_bytes(), original)


class NetworkPreflightTest(unittest.TestCase):
    def test_wrong_evm_chain_is_rejected_and_only_identity_is_called(self):
        def mocked(req, timeout):
            self.assertEqual(json.loads(req.data)["method"], "eth_chainId")
            return io.BytesIO(b'{"jsonrpc":"2.0","id":1,"result":"0x2105"}')
        result = check(NETWORKS[0], mocked)
        self.assertFalse(result["ok"])
        self.assertEqual(result["observed"], 8453)

    def test_ton_requires_testnet_global_id(self):
        def mocked(req, timeout):
            self.assertIsNone(req.data)
            return io.BytesIO(b'{"last":{"global_id":-3}}')
        self.assertTrue(check(NETWORKS[2], mocked)["ok"])


if __name__ == "__main__":
    unittest.main()
