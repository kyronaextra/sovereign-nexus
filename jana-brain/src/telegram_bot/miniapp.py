"""Telegram Mini App, serverless design: a PURE STATIC page + the bot (long polling, inside the Nexus box).

There is no API and no backend of its own:

  bot -> page   The bot opens the page from a reply-keyboard button whose URL carries a read-only SNAPSHOT in the
                URL *fragment* (`#d=<base64url json>`): balance, status, recent payments, the latest receive QR.
                A fragment is never sent to the static host, so the host sees nothing.
  page -> bot   Forms call Telegram.WebApp.sendData(json). Telegram delivers that to the bot as a service message
                from the real, authenticated user, so no HMAC / initData check is needed. The bot only accepts it
                from the owner, in a private chat, and routes it through the SAME service as /receive and /send.
                Sends still end in an inline Confirm / Cancel button in the chat: the page can never move money.

sendData only works for Mini Apps opened from a reply-keyboard button (not the menu button), which is why the
bot attaches the button to /start, /app and its replies. The page can sit on any free static host
(GitHub Pages, Cloudflare Pages, Netlify); nothing is published by this repo.
"""
from __future__ import annotations

import base64
import io
import json
import time
from pathlib import Path

from .service import Service, UserError, eip681, fmt_units

STATIC_DIR = Path(__file__).resolve().parents[2] / "telegram_app"
MAX_URL = 1900            # keep well under Telegram's button URL limit
MAX_WEBAPP_DATA = 512     # sendData is capped at 4096 by Telegram; we accept far less
ACTIONS = ("receive", "send", "refresh")


def qr_matrix(data: str) -> tuple[int, str]:
    """(size, base64 of row-major bits, 1 = dark). The page draws it; no JS QR library needed."""
    import segno
    q = segno.make(data, error="m", micro=False)
    rows = [list(r) for r in q.matrix]
    n = len(rows)
    bits = "".join("1" if c else "0" for r in rows for c in r)
    bits += "0" * (-len(bits) % 8)
    raw = bytes(int(bits[i:i + 8], 2) for i in range(0, len(bits), 8))
    return n, base64.b64encode(raw).decode()


def qr_png(data: str) -> bytes:
    import segno
    buf = io.BytesIO()
    segno.make(data, error="m").save(buf, kind="png", scale=8, border=3)
    return buf.getvalue()


def encode_fragment(snap: dict) -> str:
    raw = json.dumps(snap, ensure_ascii=False, separators=(",", ":")).encode()
    return base64.urlsafe_b64encode(raw).decode().rstrip("=")


def decode_fragment(frag: str) -> dict:
    return json.loads(base64.urlsafe_b64decode(frag + "=" * (-len(frag) % 4)))


def build_snapshot(svc: Service, now: float | None = None) -> dict:
    """Compact read-only view for the page. Every section is best-effort; a failing read is simply left out."""
    snap: dict = {"t": int(now or time.time())}
    try:
        b = svc.balance()
        snap["b"] = {"j": b["x402jana"], "e": b["eth"], "a": b["address"]}
    except Exception:
        pass
    try:
        s = svc.status()
        snap["s"] = {"ja": int(s["janus"]), "im": int(s["imper"]), "st": s["settlement"], "tx": s["caps"]["per_tx"], "d": s["caps"]["daily"], "u": s["caps"]["daily_used"]}
    except Exception:
        pass
    try:
        p = svc.payments()
        snap["r"] = [[x["amount"], x["status"], (x["tx_hash"] or "")[:12]] for x in p["received"][:4]]
        snap["x"] = [[x["amount"], x["to"][:10], x["status"], x["glyph_trace"] or ""] for x in p["sent"][:4]]
        snap["l"] = [[str(x["status"]), x["glyph_trace"] or ""] for x in p["ledger"][:3]]
    except Exception:
        pass
    try:
        req = next(iter(svc.store.list_requests(1, status=("pending", "seen"))), None)
        if req:
            uri = eip681(req["token"], req["pay_to"], req["amount_units"])
            n, m = qr_matrix(uri)
            snap["q"] = {"a": fmt_units(req["amount_units"]), "to": req["pay_to"], "n": n, "m": m}
    except Exception:
        pass
    return snap


def build_app_url(base: str, svc: Service, now: float | None = None) -> str:
    """base + '#d=<snapshot>', shrinking the snapshot until the URL fits."""
    snap = build_snapshot(svc, now)
    for drop in (None, "q", "l", "x", "r"):
        if drop:
            snap.pop(drop, None)
        url = f"{base.rstrip('/')}/#d={encode_fragment(snap)}"
        if len(url) <= MAX_URL:
            return url
    return base.rstrip("/") + "/"


def parse_webapp_data(raw: str) -> tuple[str, list[str]]:
    """sendData payload -> (command, args). Whitelist only; every value must be a short string."""
    if not isinstance(raw, str) or len(raw) > MAX_WEBAPP_DATA:
        raise UserError("That app message was too large. Ignored.")
    try:
        d = json.loads(raw)
    except ValueError:
        raise UserError("That app message was not understood. Ignored.") from None
    if not isinstance(d, dict) or d.get("a") not in ACTIONS:
        raise UserError("That app action is not supported. Ignored.")
    def s(k):
        v = d.get(k)
        if not isinstance(v, str) or not 0 < len(v) <= 80:
            raise UserError(f"Missing or invalid {k} from the app.")
        return v.strip()
    if d["a"] == "receive":
        return "/receive", [s("amount")]
    if d["a"] == "send":
        return "/send", [s("to"), s("amount")]
    return "/app", []
