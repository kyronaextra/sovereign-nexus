#!/usr/bin/env bash
# Live, read-only smoke of the IMPER price feed. Not part of run_all_tests.sh (needs network).
# Nothing is traded, no keys are used.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
ADDR="${HERMES_PRICES_ADDR:-127.0.0.1:18453}"
LOG="$(mktemp)"
cd "$ROOT/imper-command"
go run ./cmd/pricesfeed -listen "$ADDR" >"$LOG" 2>&1 &
PID=$!
cleanup() { kill "$PID" 2>/dev/null || true; wait "$PID" 2>/dev/null || true; rm -f "$LOG"; }
trap cleanup EXIT
# Wait until the listener is up (or the process dies).
ok=0
for i in 1 2 3 4 5 6 7 8 9 10; do
  if curl -sf -m 2 "http://$ADDR/health" >/dev/null 2>&1; then ok=1; break; fi
  if ! kill -0 "$PID" 2>/dev/null; then
    echo "pricesfeed exited early:" >&2
    cat "$LOG" >&2
    exit 1
  fi
  sleep 0.3
done
if [ "$ok" != 1 ]; then
  echo "pricesfeed did not become ready:" >&2
  cat "$LOG" >&2
  exit 1
fi

echo "======== GET /prices (default board) ========"
curl -sS -m 20 "http://$ADDR/prices"
echo
echo "======== GET /prices?symbol=ETH ========"
curl -sS -m 15 "http://$ADDR/prices?symbol=ETH"
echo
echo "======== GET /prices?symbol=x402JANA ========"
curl -sS -m 10 "http://$ADDR/prices?symbol=x402JANA"
echo
echo "======== GET /prices?source=polymarket&slug=... ========"
# Use a slug from the default board if present; otherwise skip.
SLUG="$(python3 - << PY
import json,urllib.request
r=json.load(urllib.request.urlopen("http://$ADDR/prices", timeout=20))
for q in r.get("quotes") or []:
    if q.get("source")=="polymarket" and q.get("symbol"):
        print(q["symbol"]); break
PY
)"
if [ -n "${SLUG:-}" ]; then
  curl -sS -m 15 "http://$ADDR/prices?source=polymarket&slug=$(python3 -c 'import urllib.parse,sys; print(urllib.parse.quote(sys.argv[1], safe="-_"))' "$SLUG")"
  echo
else
  echo "(no polymarket slug on the board; skipped slug lookup)"
fi
echo "======== GET /health ========"
curl -sS -m 8 "http://$ADDR/health"
echo
echo "======== POST /prices (must be 405) ========"
code="$(curl -sS -m 8 -o /tmp/prices_post_body -w "%{http_code}" -X POST "http://$ADDR/prices" -d '{"side":"buy"}')"
echo "HTTP $code"
cat /tmp/prices_post_body
echo
if [ "$code" != "405" ]; then
  echo "POST was not refused" >&2
  exit 1
fi
echo "LIVE SMOKE OK (read-only)"
