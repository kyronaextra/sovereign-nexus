#!/usr/bin/env python3
"""Write a sanitized, secret-free Coinbase *balance* snapshot for JANA /price.

The Telegram bot cannot call Coinbase MCP. After a read-only MCP refresh
(coinbase_balance + coinbase_agent_controls_get only — never convert_execute,
orders, transfers, or x402_pay), pipe the two JSON payloads in:

  python3 scripts/write_coinbase_snapshot.py \\
      --balance-json /path/to/balance.json \\
      --controls-json /path/to/controls.json \\
      --out /workspace/sovereign-nexus/telegram-data/coinbase-balances.json

Or one object on stdin: {"balance": {...}, "controls": {...}}

Account UUIDs and other identifiers are stripped. Mode 600. Nothing is traded.
"""
from __future__ import annotations

import argparse
import json
import sys
from datetime import datetime, timezone
from pathlib import Path

# Allow running from the repo root without installing the package.
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "jana-brain" / "src"))
from telegram_bot.coinbase_snapshot import sanitize_mcp, snapshot_path, write_snapshot  # noqa: E402


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--balance-json", type=Path, help="coinbase_balance JSON file")
    p.add_argument("--controls-json", type=Path, help="coinbase_agent_controls_get JSON file")
    p.add_argument("--out", type=Path, help="snapshot output path")
    p.add_argument("--state-dir", default="", help="used if --out is omitted")
    args = p.parse_args()

    if args.balance_json or args.controls_json:
        balance = json.loads(args.balance_json.read_text()) if args.balance_json else {}
        controls = json.loads(args.controls_json.read_text()) if args.controls_json else {}
    else:
        raw = json.load(sys.stdin)
        if not isinstance(raw, dict):
            print("stdin must be a JSON object", file=sys.stderr)
            return 2
        balance = raw.get("balance") or raw.get("accounts") and raw or {}
        # If the user pasted coinbase_balance directly, accounts is at the top level.
        if "accounts" in raw and "balance" not in raw:
            balance = raw
        controls = raw.get("controls") or raw.get("limits") and raw or raw.get("agent") or {}
        if "limits" in raw and "controls" not in raw:
            controls = raw
    snap = sanitize_mcp(balance if isinstance(balance, dict) else {},
                        controls if isinstance(controls, dict) else {},
                        refreshed_at=datetime.now(timezone.utc))
    out = args.out or snapshot_path(args.state_dir)
    write_snapshot(out, snap)
    print(f"wrote {out} (accounts={len(snap.get('accounts') or [])}, refreshed_at={snap.get('refreshed_at')})")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
