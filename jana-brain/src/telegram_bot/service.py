"""Business logic shared by the Telegram chat commands and the Mini App API. Returns plain data.

Every entry point that can move or request money takes the caller's Telegram user id and refuses anyone
but the owner. Sends are two-step (prepare -> owner confirm); a confirm is single-use, expires, and
re-checks the caps. Testnet only (chain 421614), x402JANA only, refuses unlisted tokens and mainnet.
"""
from __future__ import annotations

import logging
import secrets
import threading
import time
from dataclasses import dataclass
from decimal import Decimal

import token_allowlist as allow
import w4roman_compiler as w4

from .chain import ChainError, ChainReader
from .config import (ARBITRUM_SEPOLIA_CHAIN_ID, X402JANA_ADDRESS, X402JANA_DECIMALS, X402JANA_SYMBOL, BotConfig)
from .gateway import JanaGateway
from .payee import sha256_hex
from .store import CapExceeded, Store

log = logging.getLogger("jana.bot")
ZERO = "0x" + "0" * 40


class UserError(Exception):
    """A refusal or bad input; the message is safe to show the owner."""


class NotAuthorized(Exception):
    pass


@dataclass
class PendingSend:
    pid: str
    owner_id: int
    to: str
    units: int
    expires: float


def fmt_units(units: int, decimals: int = X402JANA_DECIMALS) -> str:
    return w4.format_units(units, decimals)


def eip681(token: str, pay_to: str, units: int) -> str:
    return f"ethereum:{token}@{ARBITRUM_SEPOLIA_CHAIN_ID}/transfer?address={pay_to}&uint256={units}"


class Service:
    def __init__(self, cfg: BotConfig, store: Store, gateway: JanaGateway, reader: ChainReader | None, now=time.time):
        self.cfg, self.store, self.gw, self.reader, self._now = cfg, store, gateway, reader, now
        self._pending: dict[str, PendingSend] = {}
        self._lock = threading.Lock()
        self._seen_unknown: set[int] = set()

    # ---- auth ----
    def is_owner(self, user_id: int | None) -> bool:
        return self.cfg.owner_id is not None and user_id is not None and user_id == self.cfg.owner_id

    def require_owner(self, user_id: int | None) -> None:
        if not self.is_owner(user_id):
            raise NotAuthorized()

    def note_unknown_user(self, user_id: int | None, username: str | None = None) -> None:
        """First contact from a non-owner: the id goes to the BOX LOG only (never to the chat)."""
        if user_id is None or user_id in self._seen_unknown:
            return
        self._seen_unknown.add(user_id)
        if self.cfg.owner_id is None:
            log.warning("unauthorized /start from telegram user id=%s: owner not configured. If this is the owner, set JANA_OWNER_TELEGRAM_ID=%s and restart.", user_id, user_id)
        else:
            log.warning("refused telegram user id=%s (not the owner)", user_id)

    # ---- token + address checks ----
    def resolve_token(self, arg: str | None):
        """x402JANA by default. Unlisted -> refuse; mainnet -> refuse; listed-but-not-enabled -> refuse."""
        if not arg or arg.lower() in (X402JANA_SYMBOL.lower(),):
            return X402JANA_ADDRESS
        toks = allow.load()
        a = arg.strip()
        t = next((x for x in toks if x.symbol.lower() == a.lower() or x.address == a.lower()), None)
        if t is None:
            raise UserError(f"{a[:20]} is not on the token allowlist. Refused.")
        if t.chain_id != ARBITRUM_SEPOLIA_CHAIN_ID:
            raise UserError("Mainnet tokens are refused: this bot is testnet only (Arbitrum Sepolia).")
        if t.address != X402JANA_ADDRESS:
            raise UserError(f"{t.symbol} is on the Nexus allowlist, but this bot only sends {X402JANA_SYMBOL}. Refused.")
        return t.address

    @staticmethod
    def check_address(a: str, own: str = "") -> str:
        a = (a or "").strip()
        if not allow._ADDR.match(a):
            raise UserError("That is not a valid 0x address (40 hex characters).")
        if a == ZERO or a.lower() == "0x" + "0" * 39 + "1":
            raise UserError("Refused: that is a burn/zero-style address.")
        if a.lower() == X402JANA_ADDRESS:
            raise UserError("Refused: that is the token contract itself.")
        if own and a.lower() == own.lower():
            raise UserError("Refused: that is JANA's own hot wallet.")
        return a.lower()

    # ---- read-only ----
    def balance(self) -> dict:
        if not self.reader or not self.cfg.payer_address:
            raise UserError("Balance needs ARB_SEPOLIA_RPC_URL and JANA_PAYER_ADDRESS to be configured.")
        try:
            tok = self.reader.token_balance(X402JANA_ADDRESS, self.cfg.payer_address)
            eth = self.reader.eth_balance(self.cfg.payer_address)
        except ChainError as e:
            raise UserError(f"Could not read the chain: {e}") from None
        return {"address": self.cfg.payer_address, "x402jana": fmt_units(tok), "x402jana_units": tok,
                "eth": w4.format_units(eth, 18), "network": "Arbitrum Sepolia (testnet)"}

    def status(self) -> dict:
        state, src = self.gw.settlement_state()
        chain = None
        if self.reader:
            try:
                cid = self.reader.chain_id()
                chain = {"chain_id": cid, "block": self.reader.block_number(), "ok": cid == ARBITRUM_SEPOLIA_CHAIN_ID}
            except ChainError:
                chain = {"ok": False}
        return {
            "janus": self.gw.probe(self.cfg.janus_addr), "imper": self.gw.probe(self.cfg.imper_addr),
            "settlement": state, "settlement_source": src, "chain": chain,
            "mainnet_allowed_in_janus_config": self.gw.mainnet_allowed(),
            "caps": {"per_tx": str(self.cfg.max_per_tx), "daily": str(self.cfg.max_daily),
                     "daily_used": fmt_units(self.store.daily_total(self._now()))},
            "network": "Arbitrum Sepolia (testnet only)", "token": X402JANA_SYMBOL,
        }

    # ---- receive ----
    def create_receive(self, amount: str) -> dict:
        if not self.reader or not self.cfg.payer_address:
            raise UserError("Receive needs ARB_SEPOLIA_RPC_URL and JANA_PAYER_ADDRESS to be configured.")
        try:
            units = w4.to_units(Decimal(str(amount).strip()), X402JANA_DECIMALS)
        except Exception as e:
            raise UserError(f"Bad amount: {e}" if isinstance(e, ValueError) else "Bad amount.") from None
        if units > w4.to_units(Decimal("1000000000"), X402JANA_DECIMALS):
            raise UserError("Amount is unreasonably large for a testnet request.")
        try:
            block = self.reader.block_number()
        except ChainError as e:
            raise UserError(f"Could not read the chain: {e}") from None
        rid = secrets.token_hex(8)
        payload = (f'{{"kind":"jana.payment-request","id":"{rid}","payTo":"{self.cfg.payer_address.lower()}",'
                   f'"units":{units},"token":"{X402JANA_ADDRESS}","chainId":{ARBITRUM_SEPOLIA_CHAIN_ID}}}').encode()
        commit = sha256_hex(payload)
        self.store.add_request(rid, block, units, X402JANA_ADDRESS, self.cfg.payer_address.lower(), commit, payload, self._now())
        return {"id": rid, "amount": fmt_units(units), "units": units, "token": X402JANA_SYMBOL, "token_address": X402JANA_ADDRESS,
                "pay_to": self.cfg.payer_address, "chain_id": ARBITRUM_SEPOLIA_CHAIN_ID, "network": "arbitrum-sepolia",
                "commitment": commit, "challenge_url": f"http://{self.cfg.payee_host}:{self.cfg.payee_port}/pay/{rid}",
                "uri": eip681(X402JANA_ADDRESS, self.cfg.payer_address, units), "status": "pending"}

    def check_incoming(self, rid: str, tx_hash: str) -> tuple[bool, dict | None]:
        """Used by the /pay/<id> endpoint: is this tx a confirmed Transfer to the request's payTo for >= amount?"""
        req = self.store.get_request(rid)
        if not req or not self.reader:
            return False, None
        try:
            rc = self.reader.receipt(tx_hash)
            if not rc or rc.get("status") != "0x1":
                return False, None
            tip = self.reader.block_number()
            for lg in self.reader.transfers_to(req["token"], req["pay_to"], int(rc["blockNumber"], 16)):
                if lg.tx_hash.lower() == tx_hash.lower() and lg.value >= req["amount_units"] and tip - lg.block + 1 >= self.cfg.confirmations:
                    return True, {"block": lg.block, "value": lg.value}
        except (ChainError, KeyError, ValueError):
            pass
        return False, None

    def refresh_requests(self) -> None:
        """Match open requests against on-chain Transfers to our address (read-only). Never claims receipt without a real tx."""
        if not self.reader:
            return
        pending = self.store.list_requests(50, status=("pending", "seen"))
        if not pending:
            return
        try:
            tip = self.reader.block_number()
            claimed = self.store.claimed_tx_hashes()
            for req in sorted(pending, key=lambda r: r["created_at"]):
                if req["tx_hash"]:   # already matched ("seen"): only the confirmation depth can change
                    rc = self.reader.receipt(req["tx_hash"])
                    if rc and rc.get("status") == "0x1" and req["paid_block"] and tip - req["paid_block"] + 1 >= self.cfg.confirmations:
                        self.store.mark_request(req["id"], "received")
                    continue
                for lg in self.reader.transfers_to(req["token"], req["pay_to"], req["created_block"]):
                    h = lg.tx_hash.lower()
                    if h in claimed or lg.value < req["amount_units"]:
                        continue
                    rc = self.reader.receipt(lg.tx_hash)
                    if not rc or rc.get("status") != "0x1":
                        continue
                    depth = tip - lg.block + 1
                    self.store.mark_request(req["id"], "received" if depth >= self.cfg.confirmations else "seen", lg.tx_hash, lg.block, lg.value)
                    claimed.add(h)
                    break
        except ChainError:
            log.warning("incoming check failed (rpc)")

    # ---- payments ----
    def payments(self) -> dict:
        self.refresh_requests()
        received = [{"id": r["id"], "amount": fmt_units(r["amount_units"]), "status": r["status"], "tx_hash": r["tx_hash"],
                     "paid": fmt_units(r["paid_units"]) if r["paid_units"] else None} for r in self.store.list_requests(8)]
        sent = [{"id": s["id"], "to": s["to_addr"], "amount": fmt_units(s["units"]), "status": s["status"], "tx_hash": s["tx_hash"],
                 "glyph_trace": s["glyph"], "reason": s["reason"]} for s in self.store.list_sends(8)]
        ledger, note = self.gw.ledger_report()
        led = [{"decree_id": p.get("decree_id"), "part": p.get("part"), "status": p.get("status"), "tx_hash": p.get("tx_hash"),
                "glyph_trace": p.get("glyph_trace")} for p in ledger[-8:]]
        return {"received": received, "sent": sent, "ledger": led, "ledger_note": note}

    # ---- send (two steps) ----
    def prepare_send(self, user_id: int | None, to: str, amount: str, token_arg: str | None = None) -> dict:
        self.require_owner(user_id)
        if not self.cfg.payer_address:
            raise UserError("JANA_PAYER_ADDRESS is not configured (public address of the JANA hot wallet).")
        if self.gw.mainnet_allowed():
            raise UserError("Refused: JANUS is configured with allow_mainnet. This bot is testnet only.")
        self.resolve_token(token_arg)
        to = self.check_address(to, self.cfg.payer_address)
        try:
            units = w4.to_units(Decimal(str(amount).strip()), X402JANA_DECIMALS)
        except Exception as e:
            raise UserError(f"Bad amount: {e}" if isinstance(e, ValueError) else "Bad amount.") from None
        cap_tx = w4.to_units(self.cfg.max_per_tx, X402JANA_DECIMALS)
        cap_day = w4.to_units(self.cfg.max_daily, X402JANA_DECIMALS)
        if units > cap_tx:
            raise UserError(f"Over the per-transaction cap of {self.cfg.max_per_tx} {X402JANA_SYMBOL}. Refused.")
        used = self.store.daily_total(self._now())
        if used + units > cap_day:
            raise UserError(f"Over the daily cap of {self.cfg.max_daily} {X402JANA_SYMBOL} ({fmt_units(used)} already used in 24h). Refused.")
        pid = secrets.token_hex(8)
        with self._lock:
            now = self._now()
            self._pending = {k: v for k, v in self._pending.items() if v.expires > now}
            self._pending[pid] = PendingSend(pid, user_id, to, units, now + self.cfg.pending_ttl_secs)
        state, _ = self.gw.settlement_state()
        return {"pid": pid, "to": to, "amount": fmt_units(units), "units": units, "token": X402JANA_SYMBOL, "settlement": state,
                "expires_in": self.cfg.pending_ttl_secs, "network": "Arbitrum Sepolia (testnet)"}

    def cancel_send(self, user_id: int | None, pid: str) -> bool:
        self.require_owner(user_id)
        with self._lock:
            return self._pending.pop(pid, None) is not None

    def confirm_send(self, user_id: int | None, pid: str) -> dict:
        self.require_owner(user_id)
        with self._lock:  # single use: pop first
            p = self._pending.pop(pid, None)
        if p is None or p.owner_id != user_id:
            raise UserError("That send is no longer pending (already used, cancelled or expired). Nothing was sent.")
        if p.expires <= self._now():
            raise UserError("That confirmation expired. Nothing was sent. Run /send again.")
        cap_day = w4.to_units(self.cfg.max_daily, X402JANA_DECIMALS)
        sid = pid
        try:
            self.store.reserve_send(sid, p.to, p.units, X402JANA_ADDRESS, cap_day, self._now())
        except CapExceeded:
            raise UserError(f"Over the daily cap of {self.cfg.max_daily} {X402JANA_SYMBOL}. Nothing was sent.") from None
        try:
            out = self.gw.send(p.to, p.units)
        except Exception as e:
            self.store.finish_send(sid, "error", None, None, e.__class__.__name__, "gateway error before any receipt", counted=False)
            log.warning("send failed before submit: %s", e.__class__.__name__)
            raise UserError(f"Could not hand the payment to the gateway ({e.__class__.__name__}: {e}). Nothing was sent.") from None
        s = out.summary
        self.store.finish_send(sid, out.status, s.get("tx_hash"), s.get("glyph_trace"), s.get("reason"), s.get("message"), out.counted)
        return {"to": p.to, "amount": fmt_units(p.units), "token": X402JANA_SYMBOL, **s}
