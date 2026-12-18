"""Exercise Base -> Ethereum -> TON with a fixed message and no token code."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[1] / "jana-brain" / "src"))
from sovereign_orchestrator import BASE, FixtureReceipt, SovereignOrchestrator


def proof():
    with tempfile.TemporaryDirectory() as scratch, subprocess.Popen(
        ["node", str(HERE / "message-probe-worker.mjs")], stdin=subprocess.PIPE,
        stdout=subprocess.PIPE, text=True
    ) as node:
        db = SovereignOrchestrator(Path(scratch) / "probe.sqlite")
        def invoke(payload):
            node.stdin.write(json.dumps(payload) + "\n")
            node.stdin.flush()
            answer = json.loads(node.stdout.readline())
            if "error" in answer:
                raise ValueError(answer["error"])
            return answer
        try:
            r = FixtureReceipt(**invoke({"op": "start"}))
            db.start(r.transfer, BASE, r.commitment, workflow="message_only")
            db.record_fixture(r)
            for i in (1, 2):
                [item] = db.queued()
                command = {"op":"deliver", "id":item["transfer"], "step":i,
                           "target":item["target"], "previous_tx":item["previous_tx"]}
                receipt = invoke(command)
                if invoke(command) != receipt:
                    raise RuntimeError("retry produced a new receipt")
                status = db.record_fixture(FixtureReceipt(**receipt))
            if db.queued() or status != "message_delivered_local":
                raise RuntimeError("probe did not finish")
            return {"mode":"local_simulation", "receipt":status, "onchain":False,
                    "token_operations":0, "synthetic_receipts":db.audit(r.transfer)}
        finally:
            db.close()
            node.stdin.close()
            node.wait(timeout=5)


if __name__ == "__main__":
    print(json.dumps(proof(), indent=2))
