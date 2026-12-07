import io
import json
from pathlib import Path
import subprocess
import sys
import unittest

from preflight_testnets import NETWORKS, check
from message_only import proof, SovereignOrchestrator, FixtureReceipt, BASE

class ReadOnlyRPC(unittest.TestCase):
    def test_private_config_passes_url_without_printing_it(self):
        secret = "fixture-secret-not-for-logs"
        url = "https://example.com/" + secret
        def opened(req, timeout):
            self.assertEqual(req.full_url, url)
            self.assertEqual(json.loads(req.data)["method"], "eth_chainId")
            return io.BytesIO(b'{"jsonrpc":"2.0","id":1,"result":"0x14a34"}')
        result = check(NETWORKS[0], opened, {"JANA_BASE_SEPOLIA_RPC_URL":url}, require_private=True)
        self.assertTrue(result["ok"])
        self.assertNotIn(secret, json.dumps(result))

    def test_block_height_runs_only_after_correct_identity(self):
        answers = {"eth_chainId": b'{"jsonrpc":"2.0","id":1,"result":"0x14a34"}',
                   "eth_blockNumber": b'{"jsonrpc":"2.0","id":2,"result":"0x123"}'}
        observed = []
        def opened(req, timeout):
            method = json.loads(req.data)["method"]
            observed.append(method)
            return io.BytesIO(answers[method])
        self.assertEqual(check(NETWORKS[0], opened, {}, probe_height=True)["height"], 291)
        self.assertEqual(observed, ["eth_chainId", "eth_blockNumber"])

    def test_private_mode_cannot_fall_back_to_public(self):
        def blocked(*args, **kwargs):
            self.fail("made an RPC request without private configuration")
        self.assertEqual(check(NETWORKS[0], blocked, {}, require_private=True)["error"], "private_config_missing")

    def test_ton_key_not_sent_to_non_toncenter_host(self):
        def blocked(*args, **kwargs):
            self.fail("attempted to send a TON Center key to another host")
        env = {"JANA_TON_TESTNET_RPC_URL":"https://example.com/read", "JANA_TON_TESTNET_API_KEY":"fixture"}
        self.assertEqual(check(NETWORKS[2], blocked, env)["error"], "invalid_endpoint")

    def test_ton_uses_header_only(self):
        def opened(req, timeout):
            self.assertEqual(dict(req.header_items()).get("X-api-key"), "fixture")
            self.assertNotIn("fixture", req.full_url)
            self.assertIsNone(req.data)
            return io.BytesIO(b'{"last":{"global_id":-3}}')
        self.assertTrue(check(NETWORKS[2], opened, {"JANA_TON_TESTNET_API_KEY":"fixture"},
                              require_private=True)["ok"])

class MessageOnly(unittest.TestCase):
    def test_route_finishes_with_no_token_ops(self):
        result = proof()
        self.assertIs(result["onchain"], False)
        self.assertEqual(result["token_operations"], 0)
        self.assertEqual(result["receipt"], "message_delivered_local")
        self.assertEqual(len(result["synthetic_receipts"]), 3)

    def test_rpc_probe_has_no_token_operations(self):
        worker = Path(__file__).with_name("message-probe-worker.mjs")
        bad = '{"op":"start","amount":1}\n'
        result = subprocess.run(["node", str(worker)], input=bad, text=True, capture_output=True, check=True, timeout=10)
        self.assertIn("no token", json.loads(result.stdout)["error"])

    def test_orchestrator_rejects_mixing_message_and_token_evidence(self):
        db = SovereignOrchestrator(":memory:")
        self.addCleanup(db.close)
        tag = "a"*64
        db.start("probe/1", BASE, tag, workflow="message_only")
        evidence = FixtureReceipt("probe/1", 0, BASE, "source_burn", "b"*64, 0, tag, True, True)
        with self.assertRaisesRegex(ValueError, "mismatch"):
            db.record_fixture(evidence)
        self.assertEqual(db.queued(), [])

if __name__ == "__main__":
    unittest.main()
