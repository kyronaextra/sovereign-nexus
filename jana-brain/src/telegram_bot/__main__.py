"""python -m telegram_bot            run the bot (long polling, in-process; no webhook, no hosted backend) + loopback payee gateway
python -m telegram_bot --check      getMe only: prints the bot's @username (never the token)
Run from jana-brain/src.  Token: TELEGRAM_BOT_TOKEN in env, /home/box/secrets/jana-telegram.env or sovereign-nexus.env."""
from __future__ import annotations

import argparse
import asyncio
import logging
import sys

from .chain import ChainReader
from .config import ConfigError, RedactingFilter, app_url_provider, load_config
from .core import BotCore
from .gateway import JanaGateway
from .payee import PayeeRegistry, PayeeServer
from .service import Service
from .store import Store
from .venice import VeniceChat

log = logging.getLogger("jana.bot")


def setup_logging(redact) -> None:
    h = logging.StreamHandler(sys.stderr)
    h.setFormatter(logging.Formatter("%(asctime)s %(levelname)s %(name)s: %(message)s"))
    h.addFilter(RedactingFilter(redact))
    root = logging.getLogger()
    root.handlers[:] = [h]
    root.setLevel(logging.INFO)
    for noisy in ("httpx", "httpcore", "telegram", "apscheduler"):   # httpx logs full request URLs, which contain the token
        logging.getLogger(noisy).setLevel(logging.WARNING)


async def _check(token: str) -> str:
    from telegram import Bot
    async with Bot(token) as bot:
        return (await bot.get_me()).username or "?"


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(prog="telegram_bot")
    ap.add_argument("--check", action="store_true", help="call getMe and print the bot username")
    a = ap.parse_args(argv)
    try:
        cfg = load_config()
    except ConfigError as e:
        print(f"config error: {e}", file=sys.stderr)
        return 2
    redact = cfg.redactor()
    setup_logging(redact)
    if not cfg.token:
        print("TELEGRAM_BOT_TOKEN is not set (env, /home/box/secrets/jana-telegram.env or sovereign-nexus.env).", file=sys.stderr)
        return 2
    if a.check:
        try:
            print("getMe ok: @" + asyncio.run(_check(cfg.token)))
            return 0
        except Exception as e:
            print(f"getMe failed ({e.__class__.__name__})", file=sys.stderr)
            return 1
    store = Store(cfg.state_dir)
    registry = PayeeRegistry()
    gw = JanaGateway(cfg, registry)
    reader = ChainReader(cfg.rpc_url) if cfg.rpc_url else None
    svc = Service(cfg, store, gw, reader)
    chat = VeniceChat(cfg.venice_key, cfg.venice_model or "llama-3.3-70b", redact=redact) if cfg.venice_key else None
    core = BotCore(svc, redact, app_url_provider(cfg), chat)
    payee = PayeeServer(cfg.payee_host, cfg.payee_port, registry, svc.check_incoming, store.get_request).start()
    from .ptb_app import build_application
    app = build_application(cfg.token, core)
    log.info("JANA Telegram bot starting (long polling, no webhook): owner %s, loopback payee gateway :%s, static mini app %s, chat %s, settlement=%s (testnet only)",
             "configured" if cfg.owner_id else "NOT configured (send /start, read the box log, set JANA_OWNER_TELEGRAM_ID)",
             payee.port, "url set" if cfg.app_url or app_url_provider(cfg)() else "not configured", "on" if chat else "off", gw.settlement_state()[0])
    try:
        app.run_polling(allowed_updates=["message", "callback_query"])
    finally:
        payee.stop()
    return 0


if __name__ == "__main__":
    sys.exit(main())
