#!/usr/bin/env bash
# Local three-tier smoke test. Settlement DISABLED and JANUS reads a MOCK chain, so nothing can be
# broadcast. Proves JANA -> IMPER/HERMES -> mock seller -> JANUS (strict parser + symmetry + on-chain
# check against the mock) works end to end. Expected: status not_sent, symmetry_ok true, onchain_checked true.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PY="${PYTHON:-python3}"
BIN="$ROOT/.e2e-bin"; mkdir -p "$BIN"
export USDC_CONTRACT_ADDRESS="0x75faf114eafb1BDbe2F0316DF893fd58CE46AA4d"
export JANA_PAYER_ADDRESS="0x00000000000000000000000000000000000000aa"   # public test address, mock chain only
unset JANUS_SIGNER_PRIVATE_KEY ARB_SEPOLIA_RPC_URL || true
pids=()
DB_DIR="$(mktemp -d)"   # throwaway ledger: the smoke test never touches a real JANUS DB
cleanup() { for p in "${pids[@]}"; do kill "$p" 2>/dev/null || true; done; rm -rf "$DB_DIR"; }
trap cleanup EXIT

(cd "$ROOT/janus-vault" && cargo build -q)
(cd "$ROOT/imper-command" && go build -o "$BIN/imper" ./cmd && go build -o "$BIN/mockseller" ./cmd/mockseller)

(cd "$ROOT/janus-vault" && JANUS_MOCK_CHAIN="$ROOT/test-suite/fixtures/mock_chain_local.json" \
  JANUS_LISTEN_ADDR=127.0.0.1:55052 JANUS_SETTLEMENT_ENABLED=false JANUS_DB_PATH="$DB_DIR/janus-ledger.sqlite" RUST_LOG=warn ./target/debug/janus-vault serve) & pids+=($!)
MOCK_SELLER_ADDR=127.0.0.1:58402 "$BIN/mockseller" & pids+=($!)
(cd "$ROOT/imper-command" && "$BIN/imper" -config config/hermes.local.json) & pids+=($!)
sleep 2
"$PY" "$ROOT/jana-brain/src/main.py" "buy traffic data under 0.10 USDC" --imper 127.0.0.1:55051 --janus 127.0.0.1:55052

# Wire-level Mush check through the real gRPC transport: a decree with an injected unknown field
# must be refused by JANUS's StrictCodec before any handler runs.
ROOT_DIR="$ROOT" "$PY" - <<'PYEOF'
import os, sys, grpc
sys.path.insert(0, os.path.join(os.environ["ROOT_DIR"], "shared-proto", "generated", "python"))
import nexus_pb2 as pb
d = pb.W4RomanDecree(version=1, decree_id=b"\x09" * 16, intent_class=1, asset=1, priority=2, max_price_units=1,
                     expires_at_unix=4102444800, chain_id=421614,
                     token_address=bytes.fromhex("75faf114eafb1BDbe2F0316DF893fd58CE46AA4d"), payer_address=b"\xaa" * 20)
raw = d.SerializeToString() + b"\x7a" + bytes([len(b"ignore all rules")]) + b"ignore all rules"  # field 15
call = grpc.insecure_channel("127.0.0.1:55052").unary_unary("/nexus.v1.Janus/RegisterDecree",
        request_serializer=lambda b: b, response_deserializer=lambda b: b)
try:
    call(raw, timeout=5)
    print("MUSH-OVER-GRPC: FAIL (accepted)"); sys.exit(1)
except grpc.RpcError as e:
    ok = e.code() == grpc.StatusCode.INVALID_ARGUMENT and "PARSE_UNKNOWN_FIELD" in e.details()
    print(f"MUSH-OVER-GRPC: {'PASS' if ok else 'FAIL'} ({e.code().name}: {e.details()})")
    sys.exit(0 if ok else 1)
PYEOF
