"""Check integer supply conservation in JANA's local simulation audit."""
import argparse
import json
import re
from pathlib import Path

SCALE = 10**9
DECIMAL = re.compile(r"(?:0|[1-9][0-9]{0,77})")
FIELDS = ("baseOutstanding", "tonOutstanding", "inFlightBase", "issuedBaseUnits")


def verify_report(report):
    if report.get("schema") != "jana-bridge-proof/v1" or report.get("mode") != "local_simulation" or report.get("onchain") is not False:
        raise ValueError("not a local JANA bridge audit")
    checkpoints = report.get("supply_checkpoints")
    if not isinstance(checkpoints, list) or len(checkpoints) != 7:
        raise ValueError("expected a baseline plus three checkpoints in each direction")
    baseline = None
    for check in checkpoints:
        raw = [check.get(n) for n in FIELDS]
        if not all(isinstance(s, str) and DECIMAL.fullmatch(s) for s in raw):
            raise ValueError("supply values must be nonnegative integer strings")
        base, ton, in_flight, issued = map(int, raw)
        if baseline is None:
            if not issued or ton or in_flight:
                raise ValueError("invalid starting supply")
            baseline = issued
        if issued != baseline or base + ton * SCALE + in_flight != issued:
            raise ValueError("supply reconciliation failed")
    if (base, ton, in_flight) != (baseline, 0, 0):
        raise ValueError("round trip did not restore original balances")
    return len(checkpoints)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("path", type=Path)
    args = p.parse_args()
    try:
        with args.path.open(encoding="utf-8") as handle:
            count = verify_report(json.load(handle))
    except (OSError, ValueError, AttributeError, TypeError) as exc:
        p.error(str(exc))
    print(f"PASS: {count} local supply checkpoints; no live tokens or transaction receipts.")


if __name__ == "__main__":
    main()
