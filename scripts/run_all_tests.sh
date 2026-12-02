#!/usr/bin/env bash
# Runs every test tier + every stress script + the local e2e smoke. Nothing is ever sent.
# On the build box: source ../tools/env.sh first. Set PYTHON to a python with grpcio/protobuf/pytest.
# If ARB_SEPOLIA_RPC_URL is set, the stress scripts ALSO run read-only against real Arbitrum Sepolia.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PY="${PYTHON:-python3}"
fail=0
step() { echo; echo "######## $1"; }
step "JANUS (Rust): cargo test";           (cd "$ROOT/janus-vault" && cargo test 2>&1 | grep -E "test result|Running|Doc-tests|FAILED|panicked") || fail=1
(cd "$ROOT/janus-vault" && cargo test -q >/dev/null 2>&1) || { echo "cargo test FAILED"; fail=1; }
step "JANUS (Rust): cargo fmt --check";    (cd "$ROOT/janus-vault" && cargo fmt --check) || { echo "cargo fmt FAILED"; fail=1; }
step "JANUS (Rust): cargo clippy";         (cd "$ROOT/janus-vault" && cargo clippy -q --all-targets -- -D warnings) || { echo "cargo clippy FAILED"; fail=1; }
step "IMPER/HERMES (Go): gofmt";           (cd "$ROOT/imper-command" && out="$(gofmt -l .)" && [ -z "$out" ] || { echo "gofmt: $out"; false; }) || fail=1
step "IMPER/HERMES (Go): go test";         (cd "$ROOT/imper-command" && go vet ./... && go test -count=1 ./...) || fail=1
step "JANA (Python): pytest";              (cd "$ROOT/jana-brain" && "$PY" -m pytest -q) || fail=1
step "stress: lying_gateway_test.sh";      PYTHON="$PY" "$ROOT/test-suite/symmetry-tests/lying_gateway_test.sh" || fail=1
step "stress: mush_injection_test.sh";     PYTHON="$PY" "$ROOT/test-suite/symmetry-tests/mush_injection_test.sh" || fail=1
step "stress: ghost_balance_test.sh";      PYTHON="$PY" "$ROOT/test-suite/symmetry-tests/ghost_balance_test.sh" || fail=1
step "stress: allowlist_test.sh";           PYTHON="$PY" "$ROOT/test-suite/symmetry-tests/allowlist_test.sh" || fail=1
step "e2e: scripts/e2e_local.sh";          PYTHON="$PY" "$ROOT/scripts/e2e_local.sh" || fail=1
step "e2e: scripts/e2e_telegram.sh";       PYTHON="$PY" "$ROOT/scripts/e2e_telegram.sh" || fail=1
echo; [ $fail = 0 ] && echo "ALL GREEN" || echo "SOMETHING FAILED"
exit $fail
