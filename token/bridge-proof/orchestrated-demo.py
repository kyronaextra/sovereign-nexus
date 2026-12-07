"""Python drives the Node fixture through the durable outbox. No network activity."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[1] / "jana-brain" / "src"))
from sovereign_orchestrator import BASE, TON, FixtureReceipt, SovereignOrchestrator


def main():
    with tempfile.TemporaryDirectory() as directory, subprocess.Popen(
        ["node", str(HERE / "fixture-worker.mjs")],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True,
    ) as node:
        db = SovereignOrchestrator(Path(directory) / "local.sqlite")

        def command(payload):
            node.stdin.write(json.dumps(payload) + "\n")
            node.stdin.flush()
            data = json.loads(node.stdout.readline())
            if "error" in data:
                raise RuntimeError(data["error"])
            return data

        try:
            for origin in (BASE, TON):
                r = FixtureReceipt(**command({"op": "start", "origin": origin}))
                db.start(r.transfer, origin, r.commitment)
                db.record_fixture(r)
                for step in (1, 2):
                    [item] = db.queued()
                    if item["transfer"] != r.transfer or item["deliver_step"] != step:
                        raise RuntimeError("outbox delivered out of order")
                    evidence = command({"op": "deliver", "id": item["transfer"], "step": step})
                    if evidence["chain"] != item["target"]:
                        raise RuntimeError("adapter returned the wrong chain")
                    status = db.record_fixture(FixtureReceipt(**evidence))
                print(json.dumps({"mode": "local_simulation", "origin": origin, "receipt": status,
                                  "chains": [e["chain"] for e in db.audit(r.transfer)],
                                  "synthetic_receipts": len(db.audit(r.transfer))}))
            balances = command({"op": "balances"})
            if balances != {"baseJana":"1000", "tonJana":"0", "inFlightBaseUnits":"0"} or db.queued():
                raise RuntimeError("round trip did not conserve supply or clear the outbox")
            print(json.dumps({"mode": "local_simulation", **balances}))
        finally:
            db.close()
            node.stdin.close()
        if node.wait(timeout=5):
            raise RuntimeError("fixture worker failed")


if __name__ == "__main__":
    main()
