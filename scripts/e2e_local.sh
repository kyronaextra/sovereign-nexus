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

# ---- Token allowlist, end to end ------------------------------------------------------------------
X402="0x4D9b4ea6B9B2E629617dd3309FA90aaC6368c6Bc"   # x402JANA TEST token (Arbitrum Sepolia). Mock chain only here.
cat > "$DB_DIR/tokens.json" <<JSON
[{"chain_id": 421614, "address": "$USDC_CONTRACT_ADDRESS", "symbol": "USDC", "decimals": 6},
 {"chain_id": 421614, "address": "$X402", "symbol": "x402JANA", "decimals": 6}]
JSON

# (1) DEFAULT stack (USDC only): JANA is configured to know x402JANA, but JANUS is not. JANUS must refuse it.
echo "-- allowlist: x402JANA against the default (USDC-only) stack must be refused"
out="$(JANA_TOKENS_FILE="$DB_DIR/tokens.json" JANA_TOKEN_SYMBOL=x402JANA "$PY" "$ROOT/jana-brain/src/main.py" "buy traffic data under 0.10 USDC" --imper 127.0.0.1:55051 --janus 127.0.0.1:55052)"
echo "$out"
echo "$out" | grep -q '"status": "rejected"' && echo "$out" | grep -q 'TOKEN_NOT_ALLOWLISTED' && echo "ALLOWLIST-DEFAULT-REFUSES-X402: PASS" || { echo "ALLOWLIST-DEFAULT-REFUSES-X402: FAIL"; exit 1; }

# (2) x402JANA stack: allowlisted in JANA (tokens file), IMPER (allowed_tokens) and JANUS (allowed_tokens).
"$PY" - "$ROOT" "$DB_DIR" "$X402" <<'PYEOF'
import json, sys
root, d, x402 = sys.argv[1:4]
toks = json.load(open(f"{d}/tokens.json"))
h = json.load(open(f"{root}/imper-command/config/hermes.local.json"))
h.update(listen_addr="127.0.0.1:56051", janus_addr="127.0.0.1:56052", allowed_tokens=toks)
h["sellers"] = [{"id": "mock-seller-x402", "url": "http://127.0.0.1:58403"}]
json.dump(h, open(f"{d}/hermes-x402.json", "w"))
c = json.load(open(f"{root}/test-suite/fixtures/mock_chain_local.json"))
usdc = "0x75faf114eafb1BDbe2F0316DF893fd58CE46AA4d"
payer = "0x00000000000000000000000000000000000000aa"
c["contracts"][x402] = 7088
c["decimals"][x402] = 6
c["token_balances"][f"{x402}:{payer}"] = "5000000"
json.dump(c, open(f"{d}/mock_chain_x402.json", "w"))
PYEOF
cp "$ROOT/janus-vault/config/janus.toml" "$DB_DIR/janus-x402.toml"
cat >> "$DB_DIR/janus-x402.toml" <<TOML

[[allowed_tokens]]
chain_id = 421614
address = "$USDC_CONTRACT_ADDRESS"
symbol = "USDC"
decimals = 6

[[allowed_tokens]]
chain_id = 421614
address = "$X402"
symbol = "x402JANA"
decimals = 6
TOML
(cd "$ROOT/janus-vault" && JANUS_CONFIG="$DB_DIR/janus-x402.toml" JANUS_MOCK_CHAIN="$DB_DIR/mock_chain_x402.json" \
  JANUS_LISTEN_ADDR=127.0.0.1:56052 JANUS_SETTLEMENT_ENABLED=false JANUS_DB_PATH="$DB_DIR/janus-ledger-x402.sqlite" RUST_LOG=warn ./target/debug/janus-vault serve) & pids+=($!)
MOCK_SELLER_ADDR=127.0.0.1:58403 USDC_CONTRACT_ADDRESS="$X402" "$BIN/mockseller" & pids+=($!)
(cd "$ROOT/imper-command" && "$BIN/imper" -config "$DB_DIR/hermes-x402.json") & pids+=($!)
sleep 2
echo "-- allowlist: x402JANA against the x402JANA-enabled stack must verify end to end (settlement off)"
out="$(JANA_TOKENS_FILE="$DB_DIR/tokens.json" JANA_TOKEN_SYMBOL=x402JANA "$PY" "$ROOT/jana-brain/src/main.py" "buy traffic data under 0.10 USDC" --imper 127.0.0.1:56051 --janus 127.0.0.1:56052)"
echo "$out"
echo "$out" | grep -q '"status": "not_sent"' && echo "$out" | grep -q '"symmetry_ok": true' && echo "$out" | grep -q '"onchain_checked": true' && echo "ALLOWLIST-X402-E2E: PASS" || { echo "ALLOWLIST-X402-E2E: FAIL"; exit 1; }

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
