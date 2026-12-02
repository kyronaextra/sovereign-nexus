#!/usr/bin/env bash
# Telegram bot -> JANA -> IMPER/HERMES -> JANUS end to end on a MOCK chain. Settlement DISABLED, no signer key,
# no Telegram network: drives the bot's Service (what /send Confirm calls) against the real gRPC stack.
# Expected: not_sent, symmetry_ok, onchain_checked, and JANUS's `∅` glyph trace. Nothing can be broadcast.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PY="${PYTHON:-python3}"
BIN="$ROOT/.e2e-bin"; mkdir -p "$BIN"
unset JANUS_SIGNER_PRIVATE_KEY ARB_SEPOLIA_RPC_URL TELEGRAM_BOT_TOKEN || true
pids=(); DB_DIR="$(mktemp -d)"
cleanup() { for p in "${pids[@]}"; do kill "$p" 2>/dev/null || true; done; rm -rf "$DB_DIR"; }
trap cleanup EXIT
(cd "$ROOT/janus-vault" && cargo build -q)
(cd "$ROOT/imper-command" && go build -o "$BIN/imper" ./cmd)
JPORT=59052; IPORT=59051; PPORT=59410
"$PY" - "$ROOT" "$DB_DIR" "$IPORT" "$JPORT" "$PPORT" <<'PYEOF'
import json, sys
root, d, ip, jp, pp = sys.argv[1:6]
h = json.load(open(f"{root}/imper-command/config/hermes.telegram.json"))
h.update(listen_addr=f"127.0.0.1:{ip}", janus_addr=f"127.0.0.1:{jp}")
h["sellers"] = [{"id": "jana-payee-gateway", "url": f"http://127.0.0.1:{pp}"}]
json.dump(h, open(f"{d}/hermes.json", "w"))
PYEOF
(cd "$ROOT/janus-vault" && JANUS_CONFIG=config/janus-telegram.toml JANUS_MOCK_CHAIN="$ROOT/test-suite/fixtures/mock_chain_local.json" \
  JANUS_LISTEN_ADDR=127.0.0.1:$JPORT JANUS_SETTLEMENT_ENABLED=false JANUS_DB_PATH="$DB_DIR/janus-ledger.sqlite" RUST_LOG=warn ./target/debug/janus-vault serve) & pids+=($!)
(cd "$ROOT/imper-command" && "$BIN/imper" -config "$DB_DIR/hermes.json") & pids+=($!)
sleep 2
ROOT_DIR="$ROOT" DB_DIR="$DB_DIR" IPORT=$IPORT JPORT=$JPORT PPORT=$PPORT PYTHONPATH="$ROOT/jana-brain/src" "$PY" - <<'PYEOF'
import asyncio, os, sys
from decimal import Decimal
from telegram_bot.config import BotConfig
from telegram_bot.gateway import JanaGateway
from telegram_bot.payee import PayeeRegistry, PayeeServer
from telegram_bot.service import Service
from telegram_bot.core import BotCore
from telegram_bot.store import Store

OWNER = 1
PAYER = "0x00000000000000000000000000000000000000aa"   # public test address with a balance on the MOCK chain only
DEST = "0x" + "22" * 20
cfg = BotConfig(token="", owner_id=OWNER, payer_address=PAYER, imper_addr=f"127.0.0.1:{os.environ['IPORT']}",
                janus_addr=f"127.0.0.1:{os.environ['JPORT']}", payee_port=int(os.environ["PPORT"]), state_dir=":memory:",
                settlement_env="false", janus_bin=os.environ["ROOT_DIR"] + "/janus-vault/target/debug/janus-vault",
                janus_db=os.environ["DB_DIR"] + "/janus-ledger.sqlite", max_per_tx=Decimal(100), max_daily=Decimal(1000))
reg, store = PayeeRegistry(), Store(":memory:")
gw = JanaGateway(cfg, reg)
svc = Service(cfg, store, gw, None)
core = BotCore(svc)
srv = PayeeServer("127.0.0.1", cfg.payee_port, reg, svc.check_incoming, store.get_request).start()
try:
    st = asyncio.run(core.handle_text(OWNER, "/status")).text
    print(st)
    assert "JANUS: up" in st and "IMPER/HERMES: up" in st and "Settlement: OFF" in st, "stack not healthy"
    r = asyncio.run(core.handle_text(OWNER, f"/send {DEST} 2"))
    pid = r.buttons[0][1].split(":")[1]
    out = asyncio.run(core.handle_callback(OWNER, f"ok:{pid}")).text
    print(out)
    assert "∅" in out and "NOT sent" in out and "S ↑ ◇ ↔ ⊛ ∅" in out and "Tx:" not in out, "expected verified-not-sent with the void trace"
    row = store.list_sends(1)[0]
    assert row["status"] == "not_sent" and row["tx_hash"] is None and store.daily_total() == 0
    bad = asyncio.run(core.handle_text(OWNER, f"/send {DEST} 2 USDC")).text
    assert "only sends x402JANA" in bad
    print("TELEGRAM-E2E-VERIFIED-NOT-SENT: PASS")
finally:
    srv.stop()
PYEOF
