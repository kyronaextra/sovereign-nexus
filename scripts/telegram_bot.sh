#!/usr/bin/env bash
# Run the JANA Telegram bot INSIDE the Nexus box: JANUS + IMPER/HERMES + the bot (long polling, no webhook).
#   scripts/telegram_bot.sh start | stop | status | check
# Testnet only. JANUS_SETTLEMENT_ENABLED is forced to false here; real sends are a separate, explicit decision.
# Secrets: JANUS gets ONLY the RPC URL (no signer key, so it cannot sign even if settlement were flipped);
# the bot gets only its own env files. Every process starts from a clean environment (env -i).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
NEXUS="$(cd "$ROOT/.." && pwd)"
STATE="${JANA_BOT_STATE_DIR:-$NEXUS/telegram-data}"
LOG="${JANA_BOT_LOG:-$NEXUS/telegram-bot.log}"
SECRETS="${JANA_SECRETS_DIR:-/home/box/secrets}"
PY="${PYTHON:-$NEXUS/tools/venv/bin/python}"
JANUS_BIN="$ROOT/janus-vault/target/debug/janus-vault"
IMPER_BIN="$ROOT/.e2e-bin/imper"
CLEAN=(env -i HOME="$HOME" PATH="$PATH" LANG=C.UTF-8)
mkdir -p "$STATE"; chmod 700 "$STATE"
ENV_FILES="$SECRETS/sovereign-nexus.env:$SECRETS/jana-telegram.env:$STATE/bot.env"

rpc_url() { grep -E '^ARB_SEPOLIA_RPC_URL=' "$SECRETS/sovereign-nexus.env" 2>/dev/null | head -1 | cut -d= -f2- | tr -d "'\"" || true; }
alive() { [ -f "$STATE/$1.pid" ] && kill -0 "$(cat "$STATE/$1.pid")" 2>/dev/null; }
bot_env() {
  echo JANA_BOT_ENV_FILE="$ENV_FILES" JANA_BOT_STATE_DIR="$STATE" JANA_BOT_JANUS_BIN="$JANUS_BIN" JANUS_CONFIG="$ROOT/janus-vault/config/janus-telegram.toml" \
       JANUS_DB_PATH="$STATE/janus-ledger.sqlite" JANUS_SETTLEMENT_ENABLED=false IMPER_ADDR=127.0.0.1:57051 JANUS_ADDR=127.0.0.1:57052 HERMES_PRICES_URL=http://127.0.0.1:57053 PYTHONPATH="$ROOT/jana-brain/src"
}

case "${1:-}" in
  check)
    # shellcheck disable=SC2046
    "${CLEAN[@]}" $(bot_env) "$PY" -m telegram_bot --check ;;
  start)
    [ -f "$STATE/bot.env" ] || { umask 077; printf '# public, non-secret settings for the JANA bot\nJANA_PAYER_ADDRESS=%s\n' "${JANA_PAYER_ADDRESS:-0x4fe146d8c583d6bfa2f872c775665935451294a0}" > "$STATE/bot.env"; }
    [ -x "$JANUS_BIN" ] || (cd "$ROOT/janus-vault" && cargo build -q)
    [ -x "$IMPER_BIN" ] || (mkdir -p "$ROOT/.e2e-bin" && cd "$ROOT/imper-command" && go build -o "$IMPER_BIN" ./cmd)
    if ! alive janus; then
      (cd "$ROOT/janus-vault"; "${CLEAN[@]}" ARB_SEPOLIA_RPC_URL="$(rpc_url)" JANUS_CONFIG=config/janus-telegram.toml JANUS_SETTLEMENT_ENABLED=false \
        JANUS_DB_PATH="$STATE/janus-ledger.sqlite" RUST_LOG=info nohup "$JANUS_BIN" serve >> "$STATE/janus.log" 2>&1 < /dev/null & echo $! > "$STATE/janus.pid")
    fi
    if ! alive imper; then
      (cd "$ROOT/imper-command"; "${CLEAN[@]}" HERMES_PRICES_ADDR=127.0.0.1:57053 nohup "$IMPER_BIN" -config config/hermes.telegram.json >> "$STATE/imper.log" 2>&1 < /dev/null & echo $! > "$STATE/imper.pid")
    fi
    sleep 1
    if ! alive bot; then
      # shellcheck disable=SC2046
      (cd "$ROOT/jana-brain/src"; "${CLEAN[@]}" $(bot_env) nohup "$PY" -m telegram_bot >> "$LOG" 2>&1 < /dev/null & echo $! > "$STATE/bot.pid")
    fi
    sleep 2; "$0" status ;;
  stop)
    for n in bot imper janus; do alive "$n" && kill "$(cat "$STATE/$n.pid")" && echo "stopped $n"; rm -f "$STATE/$n.pid"; done ;;
  status)
    for n in janus imper bot; do alive "$n" && echo "$n: running (pid $(cat "$STATE/$n.pid"))" || echo "$n: stopped"; done
    echo "log: $LOG   state: $STATE   settlement: OFF (forced by this script)" ;;
  *) echo "usage: $0 start|stop|status|check" >&2; exit 2 ;;
esac
