import sqlite3
from pathlib import Path
import sys
import tempfile
from dataclasses import replace
import unittest
from uuid import uuid4

from fastapi.testclient import TestClient

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "jana-brain" / "src"))
from sovereign_admin import FinalizedBalance, make_admin_app

CHAIN, ASSET, WALLET = "tvm:-3", "fixture:jetton-master", "fixture:linked-wallet"
AUTH = {"Authorization": "Bearer " + "fixture-admin-token-"*2}
ENDPOINT = "/Sovereign_Admin_Override"

class OwnerResyncTests(unittest.TestCase):
    def setUp(self):
        self.root = tempfile.TemporaryDirectory()
        self.addCleanup(self.root.cleanup)
        self.path = Path(self.root.name) / "test.sqlite"
        self.read_count = 0
        self.snapshot = FinalizedBalance(CHAIN, ASSET, WALLET, 10**26, 20, "a"*64, True)
        def reader(chain, asset, wallet):
            self.read_count += 1
            self.assertEqual((chain, asset, wallet), (CHAIN, ASSET, WALLET))
            return self.snapshot
        app = make_admin_app(db_path=self.path, owner_token=AUTH["Authorization"][7:],
                            chain=CHAIN, asset=ASSET, wallets={"member-1": WALLET}, read_finalized=reader)
        self.client = TestClient(app)
        self.addCleanup(self.client.close)

    def body(self, **extra):
        return {"request_id": str(uuid4()), "subject":"member-1", "reason":"refresh after delayed receipt", **extra}

    def post(self, data, headers=AUTH):
        return self.client.post(ENDPOINT, headers=headers, json=data)

    def db_counts(self):
        with sqlite3.connect(self.path) as conn:
            return tuple(conn.execute(f"SELECT count(*) FROM {table}").fetchone()[0] for table in
                         ("jana_finalized_balance_cache","jana_owner_cache_audit"))

    def test_rejects_nonowner_and_caller_supplied_balance(self):
        self.assertEqual(self.post(self.body(), {}).status_code, 401)
        self.assertEqual(self.post(self.body(), {"Authorization":"Bearer wrong"}).status_code, 401)
        self.assertEqual(self.post(self.body(amount_units="9999")).status_code, 422)
        self.assertEqual(self.post(self.body(subject="not-linked")).status_code, 404)
        self.assertEqual(self.read_count, 0)
        self.assertEqual(self.db_counts(), (0, 0))

    def test_exact_integer_cache_and_idempotent_retry(self):
        b = self.body()
        first = self.post(b)
        self.assertEqual(first.status_code, 200)
        self.assertEqual(first.json()["balance_units"], str(10**26))
        self.assertIs(first.json()["onchain_write"], False)
        retry = self.post(b)
        self.assertIs(retry.json()["replayed"], True)
        self.assertEqual(self.read_count, 1)
        self.assertEqual(self.post({**b, "reason":"different request reason"}).status_code, 409)
        self.assertEqual(self.db_counts(), (1, 1))

    def test_stale_conflicting_or_unfinalized_cannot_overwrite(self):
        good = self.snapshot
        self.assertEqual(self.post(self.body()).status_code, 200)
        for snapshot, expected in (
            (replace(good, amount_units=1, finalized_height=19), 409),
            (replace(good, block_id="b"*64), 409),
            (replace(good, finalized=False, finalized_height=21), 503),
            (replace(good, chain="tvm:-239"), 503),
            (replace(good, amount_units=True), 503),
        ):
            self.snapshot = snapshot
            self.assertEqual(self.post(self.body()).status_code, expected)
        self.assertEqual(self.db_counts(), (1, 1))
        self.snapshot = replace(good, amount_units=7, finalized_height=21, block_id="c"*64)
        latest = self.post(self.body())
        self.assertEqual(latest.json()["old_units"], str(10**26))
        self.assertEqual(latest.json()["balance_units"], "7")
        self.assertEqual(self.db_counts(), (1, 2))

    def test_mainnet_and_empty_token_fail_closed(self):
        for cfg in ({"chain":"eip155:8453"}, {"owner_token":""}):
            args = {"db_path": self.path, "owner_token": AUTH["Authorization"][7:], "chain":CHAIN,
                    "asset": ASSET, "wallets": {"member-1":WALLET}, "read_finalized": lambda *_: self.snapshot}
            with self.assertRaises(ValueError): make_admin_app(**{**args, **cfg})


if __name__ == "__main__":
    unittest.main()
