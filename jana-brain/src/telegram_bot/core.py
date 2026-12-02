"""Library-agnostic chat layer: (user id, text) -> Reply. The PTB adapter and the tests both drive this."""
from __future__ import annotations

import asyncio
import logging
from dataclasses import dataclass, field

import secrets
import time

from . import miniapp
from .config import Redactor
from .service import NotAuthorized, Service, UserError
from .venice import ChatUnavailable, VeniceChat, extract_suggestion, looks_secret

log = logging.getLogger("jana.bot")

HELP = (
    "JANA (testnet only, Arbitrum Sepolia, x402JANA)\n\n"
    "/balance - x402JANA + ETH of JANA's hot wallet (read-only)\n"
    "/receive <amount> - make an x402 payment request\n"
    "/payments - recent received + sent payments with Lumina traces\n"
    "/send <0xaddress> <amount> - prepare a send (you must press Confirm)\n"
    "/status - gateway / JANUS health and the settlement switch\n"
    "(or just write to me: plain text is a chat with JANA. I can talk, never send.)\n"
    "/app - open the JANA Mini App (if a URL is configured)\n"
    "/help - this list"
)
REFUSED = "This is a private bot. Not authorized."


@dataclass
class Reply:
    text: str
    buttons: list[tuple[str, str]] = field(default_factory=list)   # (label, callback_data)
    web_app_url: str | None = None      # attach a reply-keyboard button that opens the Mini App at this URL
    photo: bytes | None = None          # PNG sent before the text (receive QR)


def render_send_result(r: dict) -> str:
    st = r.get("status")
    glyph = r.get("glyph_trace")
    head = f"Send to {r['to']}\n{r['amount']} {r['token']}\n"
    if st in ("confirmed", "submitted", "partial", "reverted") and r.get("tx_hash"):
        body = f"Status: {st}\nTx: {r['tx_hash']}\nhttps://sepolia.arbiscan.io/tx/{r['tx_hash']}"
    elif st == "not_sent" and r.get("symmetry_ok"):
        body = "∅ Verified, NOT sent. Settlement is off, so no transaction went out and no funds moved."
    elif st == "unknown":
        body = "Status: unknown. " + (r.get("message") or "") 
    else:
        body = f"Status: {st} (nothing was sent). Reason: {r.get('reason') or 'n/a'}"
        if r.get("message"):
            body += f"\n{r['message']}"
    if glyph:
        body += f"\nTrace: {glyph}"
    return head + body


class BotCore:
    def __init__(self, svc: Service, redact: Redactor | None = None, app_url="", chat: VeniceChat | None = None):
        self.svc = svc
        self.redact = redact or Redactor()
        self.chat = chat
        self._suggestions: dict[str, tuple[int, str, str, float]] = {}
        self._app_url = app_url if callable(app_url) else (lambda: app_url)   # re-read each time (tunnel URLs change)

    @property
    def app_url(self) -> str:
        return self._app_url() or ""

    async def with_app(self, r: Reply) -> Reply:
        """Attach a fresh Mini App button (snapshot in the URL fragment) when a static page URL is configured."""
        if self.app_url and not r.buttons and not r.web_app_url:
            r.web_app_url = await asyncio.to_thread(miniapp.build_app_url, self.app_url, self.svc)
        return r

    async def handle_webapp_data(self, user_id: int | None, raw: str, private: bool = True) -> Reply:
        """Mini App sendData -> the same code path as the typed command. Owner + private chat only."""
        if not self.svc.is_owner(user_id) or not private:
            self.svc.note_unknown_user(user_id)
            return Reply(REFUSED)
        try:
            cmd, args = miniapp.parse_webapp_data(raw)
        except UserError as e:
            return Reply(str(e))
        r = await self._guarded(user_id, cmd, args)
        return await self.with_app(r) if cmd in ("/receive", "/app") else r

    async def handle_text(self, user_id: int | None, text: str, private: bool = True) -> Reply | None:
        text = (text or "").strip()
        if not text:
            return None
        if not text.startswith("/"):
            return await self._chat(user_id, text, private)
        cmd, _, rest = text.partition(" ")
        cmd = cmd.split("@", 1)[0].lower()
        if not self.svc.is_owner(user_id) or not private:
            if cmd == "/start" or not self.svc.is_owner(user_id):
                self.svc.note_unknown_user(user_id)
            return Reply(REFUSED)
        r = await self._guarded(user_id, cmd, rest.split())
        return await self.with_app(r) if cmd in ("/start", "/app", "/receive") else r

    async def _chat(self, user_id: int | None, text: str, private: bool) -> Reply:
        """Plain text = chat with JANA (Venice). The model only ever produces text; see venice.py for the hard rules."""
        if not self.svc.is_owner(user_id) or not private:
            self.svc.note_unknown_user(user_id)
            return Reply(REFUSED)
        if self.chat is None or not self.chat.enabled:
            return Reply("Chat is off (no VENICE_API_KEY is configured). Commands still work: /help")
        if looks_secret(text, self.redact):
            return Reply("That looks like a secret (a key, token or recovery phrase), so I did not send it anywhere. Never share those, not even with me.")
        try:
            out = await asyncio.to_thread(self.chat.ask, text)
        except ChatUnavailable as e:
            log.warning("chat unavailable: %s", e)
            return Reply("JANA's chat is unavailable right now. Commands still work: /help")
        out = self.redact(out)
        sug = extract_suggestion(out)
        if not sug:
            return Reply(out)
        sid, now = secrets.token_hex(6), time.time()
        self._suggestions = {k: v for k, v in self._suggestions.items() if v[3] > now}
        self._suggestions[sid] = (user_id, sug[0], sug[1], now + 300)
        return Reply(out + "\n\n(Suggestion only. Nothing is sent until you prepare it and press Confirm.)",
                     [("Prepare this send", f"sg:{sid}"), ("Ignore", f"no:{sid}")])

    async def _guarded(self, user_id, cmd, args) -> Reply:
        try:
            return await self._dispatch(user_id, cmd, args)
        except NotAuthorized:
            return Reply(REFUSED)
        except UserError as e:
            return Reply(self.redact(str(e)))
        except Exception as e:  # never leak internals (they can embed URLs); log the class only
            log.warning("command %s failed: %s", cmd, e.__class__.__name__)
            return Reply("Something went wrong. Nothing was sent. Check the box log.")

    async def _dispatch(self, uid: int, cmd: str, args: list[str]) -> Reply:
        s = self.svc
        if cmd in ("/start", "/help"):
            return Reply(("Welcome back, owner.\n\n" if cmd == "/start" else "") + HELP)
        if cmd == "/balance":
            b = await asyncio.to_thread(s.balance)
            return Reply(f"JANA hot wallet {b['address']}\n{b['x402jana']} x402JANA\n{b['eth']} ETH\n{b['network']}")
        if cmd == "/status":
            st = await asyncio.to_thread(s.status)
            ch = st["chain"]
            chain = "not configured" if ch is None else (f"ok, chain {ch['chain_id']}, block {ch['block']}" if ch.get("ok") else "unreachable or wrong chain")
            return Reply(
                f"JANUS: {'up' if st['janus'] else 'DOWN'}\nIMPER/HERMES: {'up' if st['imper'] else 'DOWN'}\nChain RPC: {chain}\n"
                f"Settlement: {st['settlement']} (per {st['settlement_source']}; JANUS is the authority)\n"
                f"Chat: {'on (Venice)' if self.chat is not None and self.chat.enabled else 'off (no VENICE_API_KEY)'}\n"
                f"Caps: {st['caps']['per_tx']}/tx, {st['caps']['daily']}/day ({st['caps']['daily_used']} used in 24h)\n{st['network']}"
                + ("\nWARNING: JANUS config allows mainnet. Sends are refused." if st["mainnet_allowed_in_janus_config"] else ""))
        if cmd == "/receive":
            if len(args) != 1:
                return Reply("Usage: /receive <amount>   e.g. /receive 5")
            r = await asyncio.to_thread(s.create_receive, args[0])
            return Reply(photo=miniapp.qr_png(r["uri"]), text=(
                f"x402 payment request {r['id']}\nPay {r['amount']} {r['token']} on Arbitrum Sepolia to:\n{r['pay_to']}\n"
                f"Token: {r['token_address']}\nCommitment (sha256): {r['commitment']}\n402 challenge (local gateway): {r['challenge_url']}\n"
                f"Wallet URI: {r['uri']}\n\nNothing is received yet. It counts only once a real on-chain transfer is seen; check /payments."))
        if cmd == "/payments":
            p = await asyncio.to_thread(s.payments)
            lines = ["Received (requests):"]
            lines += [f"  {x['id'][:8]} {x['amount']} x402JANA {x['status']}" + (f" tx {x['tx_hash']}" if x["tx_hash"] else "") for x in p["received"]]
            if not p["received"]:
                lines.append("  none")
            lines.append("Sent:")
            lines += [f"  {x['amount']} to {x['to'][:10]}… {x['status']}" + (f" tx {x['tx_hash']}" if x["tx_hash"] else "") + (f"  {x['glyph_trace']}" if x["glyph_trace"] else "") for x in p["sent"]]
            if not p["sent"]:
                lines.append("  none")
            lines.append("JANUS ledger (open parts):" + (f" {p['ledger_note']}" if p["ledger_note"] and not p["ledger"] else ""))
            lines += [f"  {x['status']} part {x['part']}  {x['glyph_trace'] or ''}" for x in p["ledger"]]
            return Reply("\n".join(lines))
        if cmd == "/send":
            if len(args) not in (2, 3):
                return Reply("Usage: /send <0xaddress> <amount> [token]")
            r = await asyncio.to_thread(s.prepare_send, uid, args[0], args[1], args[2] if len(args) == 3 else None)
            warn = ("\n⚠ Settlement is ON: Confirm will broadcast a REAL testnet transaction." if r["settlement"] == "ON"
                    else "\nSettlement is OFF: Confirm will only verify (∅), nothing will be sent." if r["settlement"] == "OFF"
                    else "\nSettlement state unknown: JANUS decides whether anything is sent.")
            return Reply(f"Send {r['amount']} {r['token']}\nTo: {r['to']}\n{r['network']}{warn}\nExpires in {r['expires_in']}s.",
                         [("✅ Confirm", f"ok:{r['pid']}"), ("✖ Cancel", f"no:{r['pid']}")])
        if cmd == "/app":
            if not self.app_url:
                return Reply("No Mini App URL is configured yet (JANA_BOT_APP_URL, see docs/TELEGRAM_BOT.md).")
            return Reply("Tap the button below the chat to open the JANA Mini App. It shows a read-only snapshot; forms go back through me.")
        return Reply("Unknown command. /help")

    async def handle_callback(self, user_id: int | None, data: str, private: bool = True) -> Reply:
        if not self.svc.is_owner(user_id) or not private:
            self.svc.note_unknown_user(user_id)
            return Reply(REFUSED)
        kind, _, pid = (data or "").partition(":")
        if kind == "sg":   # a chat suggestion: re-run the NORMAL /send path (parse, caps, allowlist), which ends in Confirm/Cancel
            sug = self._suggestions.pop(pid, None)
            if sug is None or sug[0] != user_id or sug[3] <= time.time():
                return Reply("That suggestion expired. Nothing was sent.")
            return await self._guarded(user_id, "/send", [sug[1], sug[2]])
        try:
            if kind == "no":
                if self._suggestions.pop(pid, None) is not None:
                    return Reply("Ignored. Nothing was sent.")
                ok = self.svc.cancel_send(user_id, pid)
                return Reply("Cancelled. Nothing was sent." if ok else "Nothing pending. Nothing was sent.")
            if kind == "ok":
                r = await asyncio.to_thread(self.svc.confirm_send, user_id, pid)
                return Reply(self.redact(render_send_result(r)))
        except NotAuthorized:
            return Reply(REFUSED)
        except UserError as e:
            return Reply(self.redact(str(e)))
        except Exception as e:
            log.warning("callback failed: %s", e.__class__.__name__)
            return Reply("Something went wrong. Check the box log.")
        return Reply("Unknown action.")
