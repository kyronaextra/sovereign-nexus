"""Python drives the Node fixture through the durable outbox. No network activity."""
import argparse
import json
from pathlib import Path
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[1] / "jana-brain" / "src"))
from sovereign_orchestrator import BASE, TON, FixtureReceipt, SovereignOrchestrator


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--audit-out', type=Path, help='write a new local-simulation audit JSON file')
    args = parser.parse_args()
    if args.audit_out is not None and args.audit_out.exists():
        parser.error('--audit-out must be a new path; existing files are not overwritten')
    report = {'schema': 'jana-bridge-proof/v1', 'mode': 'local_simulation', 'onchain': False, 'transfers': [], 'supply_checkpoints': []}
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
            report['supply_checkpoints'].append({'label': 'start', **command({'op': 'supply'})})
            for origin in (BASE, TON):
                r = FixtureReceipt(**command({"op": "start", "origin": origin}))
                db.start(r.transfer, origin, r.commitment)
                db.record_fixture(r)
                report['supply_checkpoints'].append({'label': f'{origin}/source', **command({'op': 'supply'})})
                for step in (1, 2):
                    [item] = db.queued()
                    if item["transfer"] != r.transfer or item["deliver_step"] != step:
                        raise RuntimeError("outbox delivered out of order")
                    evidence = command({"op": "deliver", "id": item["transfer"], "step": step})
                    if evidence["chain"] != item["target"]:
                        raise RuntimeError("adapter returned the wrong chain")
                    status = db.record_fixture(FixtureReceipt(**evidence))
                    report['supply_checkpoints'].append({'label': f'{origin}/step-{step}', **command({'op': 'supply'})})
                audit = db.audit(r.transfer)
                report['transfers'].append({
                    'id': r.transfer, 'origin': origin, 'state': status,
                    'audit': [{**e, 'synthetic': True} for e in audit],
                })
                print(json.dumps({"mode": "local_simulation", "origin": origin, "receipt": status,
                                  "chains": [e["chain"] for e in audit],
                                  "synthetic_receipts": len(audit)}))
            balances = command({"op": "balances"})
            if balances != {"baseJana":"1000", "tonJana":"0", "inFlightBaseUnits":"0"} or db.queued():
                raise RuntimeError("round trip did not conserve supply or clear the outbox")
            print(json.dumps({"mode": "local_simulation", **balances}))
        finally:
            db.close()
            node.stdin.close()
        if node.wait(timeout=5):
            raise RuntimeError("fixture worker failed")
    report['final_balances'] = balances
    if args.audit_out is not None:
        try:
            with args.audit_out.open('x', encoding='utf-8') as target:
                json.dump(report, target, indent=2)
                target.write("\n")
        except FileExistsError:
            parser.error('--audit-out must be a new path; existing files are not overwritten')


if __name__ == "__main__":
    main()
