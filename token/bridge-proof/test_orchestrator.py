import hashlib
from dataclasses import replace
from pathlib import Path
import sqlite3
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "jana-brain" / "src"))
from sovereign_orchestrator import BASE, HUB, TON, KINDS, FixtureReceipt, SovereignOrchestrator

TAG = hashlib.sha256(b"synthetic transfer commitment").hexdigest()
def receipt(transfer, step, origin=BASE):
    route = (BASE, HUB, TON) if origin == BASE else (TON, HUB, BASE)
    tx = hashlib.sha256(f"{transfer}:{step}".encode()).hexdigest()
    return FixtureReceipt(transfer, step, route[step], KINDS[step], tx, 0, TAG, True, True)

class TestOrchestrator(unittest.TestCase):
    def test_file_restart_keeps_retry_key_and_audit(self):
        with tempfile.TemporaryDirectory() as path:
            db = str(Path(path) / "proof.sqlite")
            app = SovereignOrchestrator(db)
            app.start("in/1", BASE, TAG)
            self.assertEqual(app.record_fixture(receipt("in/1", 0)), "queued_local")
            queued = app.queued()
            self.assertEqual(queued[0]["target"], HUB)
            app.close()
            app = SovereignOrchestrator(db)
            self.assertEqual(app.queued(), queued)
            self.assertEqual(app.record_fixture(receipt("in/1", 0)), "already_recorded")
            self.assertEqual(app.queued(), queued)
            app.record_fixture(receipt("in/1", 1))
            self.assertEqual(app.queued()[0]["target"], TON)
            self.assertEqual(app.record_fixture(receipt("in/1", 2)), "settled_local")
            self.assertEqual(app.queued(), [])
            self.assertEqual([r["chain"] for r in app.audit("in/1")], [BASE, HUB, TON])
            app.close()

    def test_invalid_mismatch_failed_and_out_of_order_rejected(self):
        app = SovereignOrchestrator(":memory:")
        self.addCleanup(app.close)
        app.start("in/1", BASE, TAG)
        original = receipt("in/1", 0)
        for bad in (replace(original, finalized=False), replace(original, success=False),
                    replace(original, mode="live"), replace(original, chain=TON),
                    replace(original, commitment="f"*64), receipt("in/1", 1)):
            with self.assertRaises(ValueError): app.record_fixture(bad)
        self.assertEqual(app.queued(), [])
        self.assertEqual(app.audit("in/1"), [])

    def test_event_deduplication_spans_transfers_and_rejects_conflicts(self):
        app = SovereignOrchestrator(":memory:")
        self.addCleanup(app.close)
        app.start("in/1", BASE, TAG)
        app.start("in/2", BASE, TAG)
        r = receipt("in/1", 0)
        app.record_fixture(r)
        with self.assertRaises(sqlite3.IntegrityError):
            app.record_fixture(replace(r, transfer="in/2"))
        with self.assertRaises(ValueError):
            app.record_fixture(replace(r, tx_hash="f"*64))
        self.assertEqual(len(app.queued()), 1)

    def test_reverse_route_and_failed_final_hop_stays_pending(self):
        app = SovereignOrchestrator(":memory:")
        self.addCleanup(app.close)
        app.start("return/1", TON, TAG)
        app.record_fixture(receipt("return/1", 0, TON))
        app.record_fixture(receipt("return/1", 1, TON))
        r = receipt("return/1", 2, TON)
        with self.assertRaises(ValueError):
            app.record_fixture(replace(r, success=False))
        self.assertEqual(app.queued()[0]["target"], BASE)
        self.assertEqual(len(app.audit("return/1")), 2)
        self.assertEqual(app.record_fixture(r), "settled_local")

if __name__ == "__main__":
    unittest.main()
