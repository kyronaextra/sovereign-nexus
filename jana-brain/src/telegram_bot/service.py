"""Business logic shared by the Telegram chat commands and the Mini App API. Returns plain data.

Three roles: the owner (full access, including /send), authorized sellers (their own /receive, /payments,
/setwallet; never /send or the owner's balance), and payers (only /pay or a pay_ deep link for one
request they already have the unguessable id for). Seller requests are non-custodial: the payer sends
95% to the seller's wallet and 5% to the owner's fee address as two on-chain transfers. The bot never
holds seller funds. Sends stay owner-only, two-step (prepare -> Confirm). Testnet only (chain 421614),
x402JANA only.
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
from .checksum import ChecksumError, validate_checksum_address
from .fee import DEFAULT_FEE_BPS, SplitError, split_units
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

    def is_seller(self, user_id: int | None) -> bool:
        return user_id is not None and not self.is_owner(user_id) and self.store.is_seller(user_id)

    def role(self, user_id: int | None) -> str:
        if self.is_owner(user_id):
            return "owner"
        if self.is_seller(user_id):
            return "seller"
        return "payer"

    def require_owner(self, user_id: int | None) -> None:
        if not self.is_owner(user_id):
            raise NotAuthorized()

    def require_seller_or_owner(self, user_id: int | None) -> None:
        if not (self.is_owner(user_id) or self.is_seller(user_id)):
            raise NotAuthorized()

    def touch_contact(self, user_id: int | None, username: str | None = None) -> None:
        if user_id is not None:
            self.store.touch_contact(user_id, username, self._now())

    def note_unknown_user(self, user_id: int | None, username: str | None = None) -> None:
        """First contact from a non-owner: the id goes to the BOX LOG only (never to the chat)."""
        self.touch_contact(user_id, username)
        if user_id is None or user_id in self._seen_unknown:
            return
        self._seen_unknown.add(user_id)
        if self.cfg.owner_id is None:
            log.warning("unauthorized /start from telegram user id=%s: owner not configured. If this is the owner, set JANA_OWNER_TELEGRAM_ID=%s and restart.", user_id, user_id)
        elif self.is_seller(user_id):
            return
        else:
            log.warning("refused telegram user id=%s (not the owner; a payer unless added as a seller)", user_id)

    def fee_address(self) -> str:
        return (self.cfg.fee_address or self.cfg.payer_address or "").lower()

    # ---- sellers ----
    def resolve_person(self, token: str) -> dict:
        """Resolve a telegram id or @username (username only if they have /start-ed)."""
        t = (token or "").strip()
        if t.startswith("@"):
            c = self.store.contact_by_username(t)
            if not c:
                raise UserError(f"{t} has not opened this bot yet. They need to send /start first, then you can add them.")
            return c
        if t.isdigit() and 1 <= len(t) <= 20:
            uid = int(t)
            c = self.store.contact_by_id(uid)
            if not c:
                raise UserError("That user has not opened this bot yet. They need to send /start first, then you can add them.")
            return c
        raise UserError("Use a numeric Telegram user id, or @username of someone who has already sent /start.")

    def add_seller(self, owner_id: int | None, token: str) -> dict:
        self.require_owner(owner_id)
        person = self.resolve_person(token)
        uid = int(person["user_id"])
        if self.is_owner(uid):
            raise UserError("The owner is already the owner; no need to add them as a seller.")
        added = self.store.add_seller(uid, owner_id, self._now())
        row = self.store.get_seller(uid)
        return {"user_id": uid, "username": person.get("username"), "new": added, "wallet": row.get("wallet") if row else None}

    def remove_seller(self, owner_id: int | None, token: str) -> dict:
        self.require_owner(owner_id)
        person = self.resolve_person(token)
        uid = int(person["user_id"])
        if not self.store.remove_seller(uid):
            raise UserError("That user is not on the seller list.")
        return {"user_id": uid, "username": person.get("username")}

    def list_sellers(self, owner_id: int | None) -> list[dict]:
        self.require_owner(owner_id)
        return self.store.list_sellers()

    def set_wallet(self, user_id: int | None, addr: str) -> str:
        """Seller sets the wallet that payers send the 95% leg to. Owner cannot use this for the fee address."""
        if self.is_owner(user_id):
            raise UserError("The owner's payee is JANA_PAYER_ADDRESS / JANA_FEE_ADDRESS (env), not /setwallet.")
        if not self.is_seller(user_id):
            raise NotAuthorized()
        try:
            wallet = validate_checksum_address(addr)
        except ChecksumError as e:
            raise UserError(str(e) + " Addresses are for Arbitrum Sepolia (testnet) only.") from None
        low = wallet.lower()
        if low == ZERO or low == "0x" + "0" * 39 + "1":
            raise UserError("Refused: that is a burn/zero-style address.")
        if low == X402JANA_ADDRESS:
            raise UserError("Refused: that is the token contract itself.")
        if self.fee_address() and low == self.fee_address():
            raise UserError("Refused: a seller wallet cannot be the same as the platform fee address (the two legs must be distinct).")
        self.store.set_seller_wallet(user_id, wallet, self._now())
        return wallet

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
    def balance(self, user_id: int | None = None) -> dict:
        if user_id is not None:
            self.require_owner(user_id)
        return self._balance()

    def _balance(self) -> dict:
        if not self.reader or not self.cfg.payer_address:
            raise UserError("Balance needs ARB_SEPOLIA_RPC_URL and JANA_PAYER_ADDRESS to be configured.")
        try:
            tok = self.reader.token_balance(X402JANA_ADDRESS, self.cfg.payer_address)
            eth = self.reader.eth_balance(self.cfg.payer_address)
        except ChainError as e:
            raise UserError(f"Could not read the chain: {e}") from None
        return {"address": self.cfg.payer_address, "x402jana": fmt_units(tok), "x402jana_units": tok,
                "eth": w4.format_units(eth, 18), "network": "Arbitrum Sepolia (testnet)"}

    def status(self, user_id: int | None = None) -> dict:
        """Full status for the owner; a reduced, non-wallet view for sellers."""
        state, src = self.gw.settlement_state()
        chain = None
        if self.reader:
            try:
                cid = self.reader.chain_id()
                chain = {"chain_id": cid, "block": self.reader.block_number(), "ok": cid == ARBITRUM_SEPOLIA_CHAIN_ID}
            except ChainError:
                chain = {"ok": False}
        base = {
            "janus": self.gw.probe(self.cfg.janus_addr), "imper": self.gw.probe(self.cfg.imper_addr),
            "settlement": state, "settlement_source": src, "chain": chain,
            "network": "Arbitrum Sepolia (testnet only)", "token": X402JANA_SYMBOL, "role": self.role(user_id) if user_id is not None else "owner",
        }
        if user_id is not None and self.is_seller(user_id):
            return base  # no caps, no daily used, no owner wallet, no mainnet flag details beyond network
        base.update({
            "mainnet_allowed_in_janus_config": self.gw.mainnet_allowed(),
            "caps": {"per_tx": str(self.cfg.max_per_tx), "daily": str(self.cfg.max_daily),
                     "daily_used": fmt_units(self.store.daily_total(self._now()))},
            "fee_bps": self.cfg.fee_bps, "fee_address": self.fee_address() or None,
        })
        return base

    # ---- receive (owner = 100% to owner payee; seller = 95/5 split, non-custodial) ----
    def create_receive(self, amount: str, user_id: int | None = None) -> dict:
        if user_id is not None:
            self.require_seller_or_owner(user_id)
        if not self.reader or not self.cfg.payer_address:
            raise UserError("Receive needs ARB_SEPOLIA_RPC_URL and JANA_PAYER_ADDRESS to be configured.")
        try:
            units = w4.to_units(Decimal(str(amount).strip()), X402JANA_DECIMALS)
        except Exception as e:
            raise UserError(f"Bad amount: {e}" if isinstance(e, ValueError) else "Bad amount.") from None
        if units > w4.to_units(Decimal("1000000000"), X402JANA_DECIMALS):
            raise UserError("Amount is unreasonably large for a testnet request.")
        seller_request = user_id is not None and self.is_seller(user_id)
        if seller_request:
            row = self.store.get_seller(user_id)
            if not row or not row.get("wallet"):
                raise UserError("Set your payout wallet first with /setwallet <0xaddress> (Arbitrum Sepolia, EIP-55 checksum). The bot never holds your funds.")
            pay_to = row["wallet"]
            fee_to = self.fee_address()
            if not fee_to:
                raise UserError("The platform fee address is not configured (JANA_FEE_ADDRESS / JANA_PAYER_ADDRESS).")
            if pay_to.lower() == fee_to.lower():
                raise UserError("Your wallet is the same as the fee address; the two legs must be distinct. /setwallet with a different address.")
            try:
                seller_units, fee_units = split_units(units, self.cfg.fee_bps)
            except SplitError as e:
                raise UserError(str(e)) from None
        else:
            pay_to = self.cfg.payer_address
            fee_to = None
            seller_units, fee_units = units, 0
        try:
            block = self.reader.block_number()
        except ChainError as e:
            raise UserError(f"Could not read the chain: {e}") from None
        rid = secrets.token_hex(16)  # 32 hex chars, 128 bits — unguessable; payers need this id
        payload = (
            f'{{"kind":"jana.payment-request","id":"{rid}","payTo":"{pay_to.lower()}","units":{units},'
            f'"sellerUnits":{seller_units},"feeUnits":{fee_units},"feeTo":"{(fee_to or "").lower()}",'
            f'"token":"{X402JANA_ADDRESS}","chainId":{ARBITRUM_SEPOLIA_CHAIN_ID}}}'
        ).encode()
        commit = sha256_hex(payload)
        self.store.add_request(rid, block, units, X402JANA_ADDRESS, pay_to.lower(), commit, payload, self._now(),
                               created_by=user_id, seller_units=seller_units, fee_units=fee_units,
                               fee_to=(fee_to.lower() if fee_to else None))
        return self._request_view(self.store.get_request(rid), public=False)

    def _request_view(self, req: dict | None, public: bool = True) -> dict:
        if not req:
            raise UserError("No payment request with that id.")
        units = int(req["amount_units"])
        seller_units = int(req["seller_units"] or units)
        fee_units = int(req["fee_units"] or 0)
        split = fee_units > 0
        out = {
            "id": req["id"], "amount": fmt_units(units), "units": units, "token": X402JANA_SYMBOL,
            "token_address": X402JANA_ADDRESS, "pay_to": req["pay_to"], "chain_id": ARBITRUM_SEPOLIA_CHAIN_ID,
            "network": "arbitrum-sepolia", "commitment": req["commitment"],
            "challenge_url": f"http://{self.cfg.payee_host}:{self.cfg.payee_port}/pay/{req['id']}",
            "uri": eip681(X402JANA_ADDRESS, req["pay_to"], seller_units if split else units),
            "status": req["status"], "tx_hash": req["tx_hash"], "seller_tx": req.get("seller_tx"),
            "fee_tx": req.get("fee_tx"), "glyph_trace": req.get("glyph") or ("⚬" if req["status"] == "partial" else None),
            "split": split, "seller_units": seller_units, "fee_units": fee_units,
            "seller_amount": fmt_units(seller_units), "fee_amount": fmt_units(fee_units) if split else "0",
            "fee_to": req.get("fee_to"), "fee_bps": self.cfg.fee_bps if split else 0,
            "fee_uri": eip681(X402JANA_ADDRESS, req["fee_to"], fee_units) if split and req.get("fee_to") else None,
        }
        if not public:
            out["created_by"] = req.get("created_by")
        return out

    def pay_view(self, rid: str) -> dict:
        """Payer (or anyone who already has the unguessable id) can see this one request only."""
        rid = (rid or "").strip().lower().removeprefix("pay_")
        if not rid or any(c not in "0123456789abcdef" for c in rid) or not (16 <= len(rid) <= 32):
            raise UserError("No payment request with that id.")
        req = self.store.get_request(rid)
        if not req:
            raise UserError("No payment request with that id.")
        self.refresh_requests()
        req = self.store.get_request(rid) or req
        return self._request_view(req, public=True)

    def check_incoming(self, rid: str, tx_hash: str) -> tuple[bool, dict | None]:
        """Used by the /pay/<id> endpoint: both legs (or the single owner leg) confirmed at depth?"""
        self.refresh_requests()
        req = self.store.get_request(rid)
        if not req:
            return False, None
        if req["status"] == "received":
            return True, {"block": req.get("paid_block"), "value": req.get("paid_units")}
        return False, None

    def refresh_requests(self) -> None:
        """Match open requests against on-chain Transfers (read-only). A split request is `received` only when BOTH legs have a real tx at confirmation depth; one leg only is `partial` (⚬)."""
        if not self.reader:
            return
        pending = self.store.list_requests(50, status=("pending", "seen", "partial"))
        if not pending:
            return
        try:
            tip = self.reader.block_number()
            claimed = self.store.claimed_tx_hashes()
            depth_ok = lambda block: block is not None and tip - int(block) + 1 >= self.cfg.confirmations
            for req in sorted(pending, key=lambda r: r["created_at"]):
                self._refresh_one(req, tip, claimed, depth_ok)
        except ChainError:
            log.warning("incoming check failed (rpc)")

    def _best_transfer(self, token, to_addr, from_block, min_units, claimed):
        if not to_addr:
            return None
        best = None
        for lg in self.reader.transfers_to(token, to_addr, from_block):
            if lg.tx_hash.lower() in claimed or lg.value < min_units:
                continue
            try:
                rc = self.reader.receipt(lg.tx_hash)
            except ChainError:
                continue
            if not rc or rc.get("status") != "0x1":
                continue
            best = lg
            break
        return best

    def _refresh_one(self, req, tip, claimed, depth_ok):
        fee_units = int(req["fee_units"] or 0)
        seller_units = int(req["seller_units"] or req["amount_units"])
        # already-matched legs: only confirmation depth can change
        seller_tx, seller_block = req.get("seller_tx") or (req["tx_hash"] if not fee_units else None), req.get("seller_block") or (req["paid_block"] if not fee_units else None)
        fee_tx, fee_block = req.get("fee_tx"), req.get("fee_block")
        if not seller_tx:
            lg = self._best_transfer(req["token"], req["pay_to"], req["created_block"], seller_units, claimed)
            if lg:
                seller_tx, seller_block = lg.tx_hash, lg.block
                claimed.add(lg.tx_hash.lower())
        if fee_units and not fee_tx:
            lg = self._best_transfer(req["token"], req["fee_to"], req["created_block"], fee_units, claimed)
            if lg:
                fee_tx, fee_block = lg.tx_hash, lg.block
                claimed.add(lg.tx_hash.lower())
        if fee_units:
            seller_ready = seller_tx and depth_ok(seller_block)
            fee_ready = fee_tx and depth_ok(fee_block)
            if seller_ready and fee_ready:
                status, glyph = "received", "⚭"
            elif seller_ready or fee_ready:
                status, glyph = "partial", "⚬"
            elif seller_tx or fee_tx:
                status, glyph = "seen", None
            else:
                return
            primary = seller_tx if seller_ready and fee_ready else (seller_tx or fee_tx)
            block = max([b for b in (seller_block, fee_block) if b is not None], default=None)
            self.store.mark_request(req["id"], status, tx_hash=primary, block=block, units=req["amount_units"] if status == "received" else None,
                                    seller_tx=seller_tx, fee_tx=fee_tx, seller_block=seller_block, fee_block=fee_block, glyph=glyph)
            return
        # single-leg (owner request): persist "seen" until confirmation depth, then "received"
        if not seller_tx:
            return
        status = "received" if depth_ok(seller_block) else "seen"
        self.store.mark_request(req["id"], status, tx_hash=seller_tx, block=seller_block,
                                units=seller_units if status == "received" else None,
                                seller_tx=seller_tx, seller_block=seller_block)

    # ---- payments ----
    def payments(self, user_id: int | None = None) -> dict:
        self.refresh_requests()
        if user_id is not None and self.is_seller(user_id):
            received = [self._request_view(r, public=False) for r in self.store.list_requests(8, created_by=user_id)]
            return {"received": received, "sent": [], "ledger": [], "ledger_note": None, "role": "seller"}
        if user_id is not None:
            self.require_owner(user_id)
        received = [self._request_view(r, public=False) for r in self.store.list_requests(8)]
        sent = [{"id": s["id"], "to": s["to_addr"], "amount": fmt_units(s["units"]), "status": s["status"], "tx_hash": s["tx_hash"],
                 "glyph_trace": s["glyph"], "reason": s["reason"]} for s in self.store.list_sends(8)]
        ledger, note = self.gw.ledger_report()
        led = [{"decree_id": p.get("decree_id"), "part": p.get("part"), "status": p.get("status"), "tx_hash": p.get("tx_hash"),
                "glyph_trace": p.get("glyph_trace")} for p in ledger[-8:]]
        return {"received": received, "sent": sent, "ledger": led, "ledger_note": note, "role": "owner"}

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
