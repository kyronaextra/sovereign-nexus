#!/usr/bin/env bash
# Arbitrum Sepolia fixture. Compiles a decree only; it does not use RPC or sign.
set -euo pipefail
cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
PY=${PYTHON:-python}
export S_CHAIN_ID=421614
export USDC_CONTRACT_ADDRESS=0x75faf114eafb1BDbe2F0316DF893fd58CE46AA4d
export JANA_PAYER_ADDRESS=0x00000000000000000000000000000000000000aa
decree=$("$PY" jana-brain/src/main.py "buy traffic data under 0.10 USDC" --dry-run)
"$PY" - "$decree" <<'PY'
import json
import sys

sys.path.insert(0, "shared-proto/generated/python")
import nexus_pb2

result = json.loads(sys.argv[1])
raw = bytes.fromhex(result["w4roman_hex"])
decree = nexus_pb2.W4RomanDecree.FromString(raw)
assert result["bytes"] == len(raw)
assert decree.chain_id == 421614 and decree.max_price_units == 100_000
assert decree.payer_address == bytes.fromhex("00000000000000000000000000000000000000aa")
print(f"PASS: Arbitrum Sepolia decree, {len(raw)} bytes, 0.10 USDC limit. No transaction sent.")
PY
