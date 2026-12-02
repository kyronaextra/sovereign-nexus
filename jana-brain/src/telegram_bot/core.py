"""Library-agnostic chat layer: (user id, text) -> Reply. The PTB adapter and the tests both drive this."""
from __future__ import annotations

import asyncio
import logging
import secrets
import time
from dataclasses import dataclass, field

from . import miniapp
from .config import Redactor
from . import prices as price_mod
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
    "/price [symbol|polymarket <slug>] - live quotes (read-only, no trading); owner also sees a Coinbase balance snapshot\n"
    "/addseller <id or @user> - authorize a seller (they must have sent /start)\n"
    "/removeseller <id or @user> - drop a seller\n"
    "/sellers - list authorized sellers and their wallets\n"
    "(or just write to me: plain text is a chat with JANA. I can talk, never send.)\n"
    "/app - open the JANA Mini App (if a URL is configured)\n"
    "/help - this list"
)
SELLER_HELP = (
    "You are an authorized JANA seller (testnet only, Arbitrum Sepolia, x402JANA).\n\n"
    "/setwallet <0xaddress> - your payout wallet (EIP-55 checksum). The bot never holds your funds.\n"
    "/receive <amount> - ask a payer for that amount: they send 95% to you and a 5% platform fee to Kyleigh, as two transfers.\n"
    "/payments - your own payment requests only\n"
    "/status - gateway health (no owner wallet)\n"
    "/price [symbol|polymarket <slug>] - live quotes (read-only, no trading)\n"
    "/help - this list\n\n"
    "You cannot /send, see the owner's balance, or change settings."
)
PAYER_HELP = (
    "To pay a request, open the payment link you were sent or use /pay <request id>.\n"
    "That shows the amount, the addresses to pay, a QR, and the status. Everything else is reserved for the owner and authorized sellers."
)
PAYER_START = (
    "This is JANA, on testnet only. If you are here to pay, open the payment link you were sent, or use /pay <request id>. "
    "If you are a seller, the owner has to add you first (send /start so they can find your id)."
)
REFUSED = "This is a private bot. Not authorized."
SELLER_REFUSED = "Sellers can create payment requests and check their own payments, but cannot send funds or see the owner's wallet. Try /receive, /payments, /setwallet, /status, /price or /help."
PAYER_REFUSED = "This bot is only for paying a request. Open the payment link you were sent, or use /pay <request id>."


@dataclass
class Reply:
    text: str
    buttons: list[tuple[str, str]] = field(default_factory=list)   # (label, callback_data)
    web_app_url: str | None = None      # attach a reply-keyboard button that opens the Mini App at this URL
    photo: bytes | None = None          # PNG sent before the text (receive QR)
    photos: list = field(default_factory=list)  # list of (png_bytes, caption) for split QRs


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


def receive_reply(r: dict) -> Reply:
    """Text + QR(s) for a payment request (owner single-leg or seller 95/5 split)."""
    if r.get("split"):
        text = (
            f"x402 payment request {r['id']}\n"
            f"Total {r['amount']} {r['token']} on Arbitrum Sepolia, in TWO transfers (non-custodial; the bot never holds funds):\n"
            f"  {r['seller_amount']} (95%) to the seller:\n{r['pay_to']}\n"
            f"  {r['fee_amount']} (5% platform fee) to:\n{r['fee_to']}\n"
            f"Token: {r['token_address']}\nCommitment (sha256): {r['commitment']}\n"
            f"402 challenge (local gateway): {r['challenge_url']}\n"
            f"Seller URI: {r['uri']}\nFee URI: {r['fee_uri']}\n\n"
            f"The request is paid only when BOTH transfers are seen at 3 confirmations. "
            f"If only one leg arrives it stays partial (⚬). Share this pay link:\n"
            f"https://t.me/JANAX402_bot?start=pay_{r['id']}"
        )
        photos = [
            (miniapp.qr_png(r["uri"]), f"Seller {r['seller_amount']} {r['token']} (95%)"),
            (miniapp.qr_png(r["fee_uri"]), f"Platform fee {r['fee_amount']} {r['token']} (5%)"),
        ]
        return Reply(text=text, photos=photos)
    text = (
        f"x402 payment request {r['id']}\nPay {r['amount']} {r['token']} on Arbitrum Sepolia to:\n{r['pay_to']}\n"
        f"Token: {r['token_address']}\nCommitment (sha256): {r['commitment']}\n402 challenge (local gateway): {r['challenge_url']}\n"
        f"Wallet URI: {r['uri']}\n\nNothing is received yet. It counts only once a real on-chain transfer is seen; check /payments.\n"
        f"Pay link: https://t.me/JANAX402_bot?start=pay_{r['id']}"
    )
    png = miniapp.qr_png(r["uri"])
    return Reply(text=text, photo=png, photos=[(png, "Scan with a wallet (Arbitrum Sepolia, x402JANA)")])


def pay_reply(r: dict) -> Reply:
    st = r["status"]
    glyph = r.get("glyph_trace") or ("⚬" if st == "partial" else "")
    if r.get("split"):
        text = (
            f"Pay {r['amount']} {r['token']} on Arbitrum Sepolia in TWO transfers:\n"
            f"  {r['seller_amount']} to the seller:\n{r['pay_to']}\n"
            f"  {r['fee_amount']} platform fee (5%):\n{r['fee_to']}\n"
            f"Status: {st}" + (f"  {glyph}" if glyph else "") + "\n"
            + (f"Seller tx: {r['seller_tx']}\n" if r.get("seller_tx") else "")
            + (f"Fee tx: {r['fee_tx']}\n" if r.get("fee_tx") else "")
            + ("Paid: both transfers confirmed." if st == "received" else
               "Partial (⚬): one transfer is confirmed, the other is still missing." if st == "partial" else
               "Not paid yet. Both transfers are required.")
        )
        photos = [
            (miniapp.qr_png(r["uri"]), f"Seller {r['seller_amount']} {r['token']}"),
            (miniapp.qr_png(r["fee_uri"]), f"Platform fee {r['fee_amount']} {r['token']}"),
        ]
        return Reply(text=text, photos=photos)
    text = (
        f"Pay {r['amount']} {r['token']} on Arbitrum Sepolia to:\n{r['pay_to']}\n"
        f"Status: {st}\nToken: {r['token_address']}\nWallet URI: {r['uri']}"
        + (f"\nTx: {r['tx_hash']}" if r.get("tx_hash") else "")
    )
    png = miniapp.qr_png(r["uri"])
    return Reply(text=text, photo=png, photos=[(png, "Scan with a wallet (Arbitrum Sepolia, x402JANA)")])


class BotCore:
    def __init__(self, svc: Service, redact: Redactor | None = None, app_url="", chat: VeniceChat | None = None, prices=None):
        self.svc = svc
        self.redact = redact or Redactor()
        self.chat = chat
        self.prices = prices if prices is not None else price_mod.PriceClient()
        self._suggestions: dict[str, tuple[int, str, str, float]] = {}
        self._app_url = app_url if callable(app_url) else (lambda: app_url)   # re-read each time (tunnel URLs change)

    @property
    def app_url(self) -> str:
        return self._app_url() or ""

    async def with_app(self, r: Reply) -> Reply:
        """Attach a fresh Mini App button (snapshot in the URL fragment) when a static page URL is configured. Owner only."""
        if self.app_url and not r.buttons and not r.web_app_url:
            r.web_app_url = await asyncio.to_thread(miniapp.build_app_url, self.app_url, self.svc)
        return r

    async def handle_webapp_data(self, user_id: int | None, raw: str, private: bool = True, username: str | None = None) -> Reply:
        """Mini App sendData -> the same code path as the typed command. Owner-only (the page snapshot is the owner's)."""
        self.svc.touch_contact(user_id, username)
        if not self.svc.is_owner(user_id) or not private:
            self.svc.note_unknown_user(user_id, username)
            if self.svc.is_seller(user_id):
                return Reply(SELLER_REFUSED)
            return Reply(PAYER_REFUSED)
        try:
            cmd, args = miniapp.parse_webapp_data(raw)
        except UserError as e:
            return Reply(str(e))
        r = await self._guarded(user_id, cmd, args)
        return await self.with_app(r) if cmd in ("/receive", "/app") else r

    async def handle_text(self, user_id: int | None, text: str, private: bool = True, username: str | None = None) -> Reply | None:
        text = (text or "").strip()
        if not text:
            return None
        self.svc.touch_contact(user_id, username)
        if not text.startswith("/"):
            return await self._chat(user_id, text, private)
        cmd, _, rest = text.partition(" ")
        cmd = cmd.split("@", 1)[0].lower()
        args = rest.split() if rest.strip() else []
        if not private:
            self.svc.note_unknown_user(user_id, username)
            return Reply(PAYER_REFUSED if cmd != "/start" else PAYER_START)

        # Anyone with the unguessable id may view that one request. We never list others.
        pay_id = None
        if cmd == "/start" and args and args[0].lower().startswith("pay_"):
            pay_id = args[0][4:]
        elif cmd == "/pay":
            if len(args) != 1:
                return Reply("Usage: /pay <request id>")
            pay_id = args[0]
        if pay_id is not None:
            try:
                view = await asyncio.to_thread(self.svc.pay_view, pay_id)
            except UserError as e:
                return Reply(str(e))
            return pay_reply(view)

        role = self.svc.role(user_id)
        if role == "owner":
            r = await self._guarded(user_id, cmd, args)
            return await self.with_app(r) if cmd in ("/start", "/app", "/receive") else r
        if role == "seller":
            if cmd in ("/start", "/help"):
                return Reply(("Welcome. You are an authorized seller.\n\n" if cmd == "/start" else "") + SELLER_HELP)
            # /price is read-only. /send, /balance, admin, chat and the Mini App stay locked.
            if cmd in ("/receive", "/payments", "/status", "/setwallet", "/price"):
                return await self._guarded(user_id, cmd, args)
            return Reply(SELLER_REFUSED)
        if cmd == "/start":
            self.svc.note_unknown_user(user_id, username)
            return Reply(PAYER_START)
        if cmd == "/help":
            return Reply(PAYER_HELP)
        self.svc.note_unknown_user(user_id, username)
        return Reply(PAYER_REFUSED)

    async def _chat(self, user_id: int | None, text: str, private: bool) -> Reply:
        """Plain text = chat with JANA (Venice). Owner-only by default; the model only ever produces text."""
        if not private or not self.svc.is_owner(user_id):
            self.svc.note_unknown_user(user_id)
            if self.svc.is_seller(user_id):
                return Reply("Chat is reserved for the owner. Use /help for seller commands.")
            return Reply(PAYER_REFUSED)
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
            role = self.svc.role(user_id)
            return Reply(SELLER_REFUSED if role == "seller" else PAYER_REFUSED if role == "payer" else REFUSED)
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
            b = await asyncio.to_thread(s.balance, uid)
            return Reply(f"JANA hot wallet {b['address']}\n{b['x402jana']} x402JANA\n{b['eth']} ETH\n{b['network']}")
        if cmd == "/status":
            st = await asyncio.to_thread(s.status, uid)
            ch = st["chain"]
            chain = "not configured" if ch is None else (f"ok, chain {ch['chain_id']}, block {ch['block']}" if ch.get("ok") else "unreachable or wrong chain")
            if st.get("role") == "seller":
                return Reply(
                    f"You are an authorized seller.\nJANUS: {'up' if st['janus'] else 'DOWN'}\n"
                    f"IMPER/HERMES: {'up' if st['imper'] else 'DOWN'}\nChain RPC: {chain}\n"
                    f"Settlement: {st['settlement']} (JANUS is the authority)\n{st['network']}\n"
                    "Sellers are paid to their own wallet; the bot never holds your funds."
                )
            return Reply(
                f"JANUS: {'up' if st['janus'] else 'DOWN'}\nIMPER/HERMES: {'up' if st['imper'] else 'DOWN'}\nChain RPC: {chain}\n"
                f"Settlement: {st['settlement']} (per {st['settlement_source']}; JANUS is the authority)\n"
                f"Chat: {'on (Venice)' if self.chat is not None and self.chat.enabled else 'off (no VENICE_API_KEY)'}\n"
                f"Caps: {st['caps']['per_tx']}/tx, {st['caps']['daily']}/day ({st['caps']['daily_used']} used in 24h)\n"
                f"Seller fee: {st.get('fee_bps', 500)} bps (5%) to {st.get('fee_address') or 'n/a'}\n{st['network']}"
                + ("\nWARNING: JANUS config allows mainnet. Sends are refused." if st["mainnet_allowed_in_janus_config"] else ""))
        if cmd == "/receive":
            if len(args) != 1:
                return Reply("Usage: /receive <amount>   e.g. /receive 5")
            r = await asyncio.to_thread(s.create_receive, args[0], uid)
            return receive_reply(r)
        if cmd == "/setwallet":
            if len(args) != 1:
                return Reply("Usage: /setwallet <0xaddress>   (Arbitrum Sepolia, EIP-55 checksum)")
            wallet = await asyncio.to_thread(s.set_wallet, uid, args[0])
            return Reply(
                f"Payout wallet set to {wallet}\n"
                "Payers will send 95% here and a 5% platform fee to the owner. The bot never holds your funds."
            )
        if cmd == "/addseller":
            if len(args) != 1:
                return Reply("Usage: /addseller <telegram id or @username>   (they must have sent /start)")
            info = await asyncio.to_thread(s.add_seller, uid, args[0])
            who = f"@{info['username']}" if info.get("username") else str(info["user_id"])
            return Reply(("Added " if info["new"] else "Already a seller: ") + f"{who} (id {info['user_id']}). They can /setwallet and /receive. They cannot /send or see your wallet.")
        if cmd == "/removeseller":
            if len(args) != 1:
                return Reply("Usage: /removeseller <telegram id or @username>")
            info = await asyncio.to_thread(s.remove_seller, uid, args[0])
            return Reply(f"Removed seller {info['user_id']}. They can no longer create payment requests.")
        if cmd == "/sellers":
            rows = await asyncio.to_thread(s.list_sellers, uid)
            if not rows:
                return Reply("No authorized sellers yet. /addseller <id or @username> after they send /start.")
            lines = ["Authorized sellers:"]
            for row in rows:
                name = f"@{row['username']} " if row.get("username") else ""
                wal = row["wallet"] or "(no /setwallet yet)"
                lines.append(f"  {name}id {row['user_id']}\n    {wal}")
            return Reply("\n".join(lines))
        if cmd == "/payments":
            p = await asyncio.to_thread(s.payments, uid)
            lines = ["Received (requests):"]
            for x in p["received"]:
                extra = f"  {x['glyph_trace']}" if x.get("glyph_trace") else ""
                split = f" ({x['seller_amount']} + {x['fee_amount']} fee)" if x.get("split") else ""
                tx = f" tx {x['tx_hash']}" if x.get("tx_hash") else ""
                lines.append(f"  {x['id'][:8]} {x['amount']} x402JANA {x['status']}{split}{tx}{extra}")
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
        if cmd == "/price":
            include_balances = bool(s.is_owner(uid))
            snap = None
            if include_balances:
                from .coinbase_snapshot import snapshot_path
                snap = str(snapshot_path(getattr(s.cfg, "state_dir", "") or ""))
            try:
                text = await asyncio.to_thread(
                    price_mod.handle_price, self.prices, args,
                    include_balances=include_balances, snapshot_path=snap,
                )
            except price_mod.PriceError as e:
                return Reply(str(e) + ". Nothing was traded.")
            return Reply(text)
        return Reply("Unknown command. /help")

    async def handle_callback(self, user_id: int | None, data: str, private: bool = True, username: str | None = None) -> Reply:
        self.svc.touch_contact(user_id, username)
        if not self.svc.is_owner(user_id) or not private:
            self.svc.note_unknown_user(user_id, username)
            return Reply(SELLER_REFUSED if self.svc.is_seller(user_id) else PAYER_REFUSED)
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
