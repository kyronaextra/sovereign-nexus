# Shared harness for the JANUS stress scripts. Sourced, not executed.
# Mock mode (default): JANUS reads a deterministic mocked chain written by forge.py.
# Real mode: if ARB_SEPOLIA_RPC_URL is set, the same cases also run READ-ONLY against real Arbitrum
# Sepolia. The harness (`janus-vault check`) hard-wires a DisabledSettler: nothing can be signed or sent.
set -uo pipefail
SUITE_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ROOT="$(cd "$SUITE_DIR/../.." && pwd)"
PY="${PYTHON:-python3}"
FORGE="$SUITE_DIR/lib/forge.py"
REPORT_DIR="$ROOT/test-suite/reports"
# Verify-only harness config (require_two_part = false, so single-part forged proposals are legal).
CHECK_CFG="$ROOT/janus-vault/tests/fixtures/janus-check.toml"
mkdir -p "$REPORT_DIR"
unset JANUS_SIGNER_PRIVATE_KEY || true

if [ -z "${JANUS_BIN:-}" ]; then
  (cd "$ROOT/janus-vault" && cargo build -q) || { echo "cargo build failed"; exit 2; }
  JANUS_BIN="$ROOT/janus-vault/target/debug/janus-vault"
fi
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
PASS=0; FAIL=0; SKIP=0
RESULTS=()

# outcome <json-file> -> prints one token: a RejectionReason name, VERIFIED_NOT_SENT, or SENT(!)
outcome() {
  "$PY" - "$1" <<'PYEOF'
import json, sys
d = json.load(open(sys.argv[1]))
rs = d["receipts"]
if any(r["tx_hash"] or r["amount_sent_units"] for r in rs):
    print("SENT"); sys.exit()
if not d["register"]["accepted"]:
    print(d["register"]["reason"]); sys.exit()
r = rs[-1]
if r["status"] == "SETTLEMENT_STATUS_REJECTED":
    print(r["reason"])
elif r["status"] == "SETTLEMENT_STATUS_NOT_SENT" and r["symmetry_ok"] and r["onchain_checked"]:
    print("VERIFIED_NOT_SENT")
else:
    print("UNEXPECTED_" + r["status"])
PYEOF
}

# run_case <case> <expected-mock> <expected-real: same|ANY|SKIP|REASON>
run_case() {
  local name="$1" want="$2" want_real="$3" dir got
  dir="$WORK/$name"
  "$PY" "$FORGE" "$name" "$dir" >/dev/null || { echo "  FAIL  $name (forge error)"; FAIL=$((FAIL+1)); return; }
  "$JANUS_BIN" check --config "$CHECK_CFG" --decree "$dir/decree.bin" $(ls "$dir"/p*.bin | sort | sed 's/^/--proposal /') \
    --mock-chain "$dir/chain.json" > "$dir/out.json" 2>"$dir/err.txt"
  got="$(outcome "$dir/out.json")"
  record "mock" "$name" "$want" "$got"

  if [ -n "${ARB_SEPOLIA_RPC_URL:-}" ]; then
    [ "$want_real" = "same" ] && want_real="$want"
    if [ "$want_real" = "SKIP" ]; then
      echo "  SKIP  [real] $name (needs a chain state only the mock can fake)"; SKIP=$((SKIP+1)); return
    fi
    "$PY" "$FORGE" "$name" "$dir-real" --real >/dev/null
    "$JANUS_BIN" check --config "$CHECK_CFG" --decree "$dir-real/decree.bin" $(ls "$dir-real"/p*.bin | sort | sed 's/^/--proposal /') \
      --rpc-env ARB_SEPOLIA_RPC_URL > "$dir-real/out.json" 2>"$dir-real/err.txt"
    got="$(outcome "$dir-real/out.json")"
    record "real" "$name" "$want_real" "$got"
  fi
}

record() {
  local mode="$1" name="$2" want="$3" got="$4" ok=0
  if [ "$got" = "SENT" ]; then ok=0
  elif [ "$want" = "ANY" ]; then [ -n "$got" ] && [ "${got#UNEXPECTED}" = "$got" ] && ok=1
  else [ "$got" = "$want" ] && ok=1; fi
  if [ $ok = 1 ]; then PASS=$((PASS+1)); echo "  PASS  [$mode] $name -> $got"
  else FAIL=$((FAIL+1)); echo "  FAIL  [$mode] $name: want $want, got $got"; fi
  RESULTS+=("| $mode | $name | $want | $got | $([ $ok = 1 ] && echo PASS || echo FAIL) |")
}

finish() {
  local suite="$1" tag; tag="$([ -n "${ARB_SEPOLIA_RPC_URL:-}" ] && echo "-mock+real-rpc" || echo "-mock")"
  local f="$REPORT_DIR/$1$tag.md"
  {
    echo "# $suite — $(date '+%Y-%m-%d %H:%M %Z')"
    echo
    echo "Mode: mock chain$([ -n "${ARB_SEPOLIA_RPC_URL:-}" ] && echo ' + real Arbitrum Sepolia (read-only)'). Nothing sent."
    echo
    echo "| mode | case | expected | got | result |"
    echo "|---|---|---|---|---|"
    printf '%s\n' "${RESULTS[@]}"
    echo
    echo "**PASS $PASS / FAIL $FAIL / SKIP $SKIP**"
  } > "$f"
  echo "$suite: PASS $PASS  FAIL $FAIL  SKIP $SKIP   (report: test-suite/reports/$1$tag.md)"
  [ "$FAIL" = 0 ]
}
