"""W4Roman compiler: translates a JANA classification into a W4Roman Decree (binary Protobuf).

A decree is deterministic and carries NO free text: the user's query never leaves JANA.
Amounts are integer base units of the decree's token (6-dec USDC/x402JANA or 18-dec WETH, exact — never trimmed); addresses
are raw 20-byte values. The token must be on JANA's allowlist (token_allowlist.py).
"""
from __future__ import annotations

import os
import secrets
import sys
import time
from decimal import ROUND_DOWN, Decimal
from pathlib import Path

_GEN = os.environ.get("NEXUS_PROTO_PY") or str(Path(__file__).resolve().parents[2] / "shared-proto" / "generated" / "python")
if _GEN not in sys.path:
    sys.path.insert(0, _GEN)

import nexus_pb2 as pb  # noqa: E402  (generated from shared-proto/nexus.proto)
import token_allowlist as tokens  # noqa: E402
from token_allowlist import TokenNotAllowlisted  # noqa: E402,F401  (re-exported for callers)

ARBITRUM_SEPOLIA_CHAIN_ID = 421614
USDC_DECIMALS = 6
WETH_DECIMALS = 18
# Ledger INTEGER / running totals top out at signed i64 (~9.22 ETH at 18 decimals).
MAX_LEDGER_UNITS = (1 << 63) - 1
W4ROMAN_VERSION = 1

PRIORITY = {"low": pb.PRIORITY_LOW, "normal": pb.PRIORITY_NORMAL, "high": pb.PRIORITY_HIGH}
INTENT_CLASS = {"purchase_data": pb.INTENT_CLASS_PURCHASE_DATA, "purchase_service": pb.INTENT_CLASS_PURCHASE_SERVICE}
ASSET = {
    "traffic_data": pb.ASSET_CLASS_TRAFFIC_DATA,
    "weather_data": pb.ASSET_CLASS_WEATHER_DATA,
    "price_feed": pb.ASSET_CLASS_PRICE_FEED,
    "compute": pb.ASSET_CLASS_COMPUTE,
}


def to_units(amount: Decimal | str, decimals: int) -> int:
    """Exact integer base units. Extra fractional digits are refused, not rounded or trimmed."""
    if not isinstance(decimals, int) or decimals < 0 or decimals > 18:
        raise ValueError(f"decimals {decimals} unsupported (only 0..=18)")
    d = Decimal(str(amount))
    if d <= 0:
        raise ValueError("amount must be > 0")
    q = d.quantize(Decimal(1).scaleb(-decimals), rounding=ROUND_DOWN)
    if q != d:
        raise ValueError(f"token supports at most {decimals} decimals (extra precision is refused, not trimmed)")
    units = int(q.scaleb(decimals))
    if units > MAX_LEDGER_UNITS:
        raise ValueError("amount exceeds i64::MAX base units (ledger / running-total width)")
    return units


def format_units(units: int, decimals: int) -> str:
    """Display only: strip trailing zeros. Does not change the integer value."""
    s = format(Decimal(units).scaleb(-decimals), "f")
    if "." in s:
        s = s.rstrip("0").rstrip(".")
    return s or "0"


def usdc_to_units(amount: Decimal | str) -> int:
    """6-dec wrapper around `to_units` (USDC / x402JANA)."""
    try:
        return to_units(amount, USDC_DECIMALS)
    except ValueError as e:
        if "at most 6 decimals" in str(e):
            raise ValueError("USDC supports at most 6 decimals") from e
        raise


def units_to_usdc(units: int) -> Decimal:
    return Decimal(units).scaleb(-USDC_DECIMALS)


def address_bytes(addr: str, field: str) -> bytes:
    h = addr.strip().removeprefix("0x").removeprefix("0X")
    try:
        b = bytes.fromhex(h)
    except ValueError:
        raise ValueError(f"{field} is not hex") from None
    if len(b) != 20:
        raise ValueError(f"{field} must be a 20-byte address")
    return b


def compile_decree(
    c,  # main.Classification
    *,
    token_address: str | None = None,
    token_symbol: str | None = None,
    payer_address: str | None = None,
    merchant_address: str | None = None,
    chain_id: int = ARBITRUM_SEPOLIA_CHAIN_ID,
    ttl_secs: int = 600,
    now: float | None = None,
    decree_id: bytes | None = None,
) -> pb.W4RomanDecree:
    if not c.allowed:
        raise PermissionError(c.reason or "SovereignL vetoed this intent")
    if c.max_price_usdc is None:
        raise ValueError("a max price is required (Directive 1: IMPER never asks 'how much?')")
    if c.intent_class not in INTENT_CLASS or c.asset not in ASSET:
        raise ValueError("intent class / asset not in the W4Roman vocabulary")
    allowed = tokens.load()
    sym = token_symbol if token_symbol is not None else os.environ.get("JANA_TOKEN_SYMBOL", "")
    if token_address is not None:
        token = token_address
    elif sym:
        found = tokens.find_by_symbol(allowed, chain_id, sym)
        if found is None:
            raise TokenNotAllowlisted(f"token symbol {sym!r} is not on the allowlist for chain {chain_id}")
        token = found.address
    else:
        token = os.environ.get("USDC_CONTRACT_ADDRESS", "")
    payer = payer_address if payer_address is not None else os.environ.get("JANA_PAYER_ADDRESS", "")
    if not token:
        raise ValueError("no token selected: pass token_address/token_symbol or set JANA_TOKEN_SYMBOL or USDC_CONTRACT_ADDRESS")
    if not payer:
        raise ValueError("JANA_PAYER_ADDRESS (the user's own public address) is not set")
    token = "0x" + address_bytes(token, "token_address").hex()  # malformed -> ValueError, not an allowlist miss
    spec = tokens.find_by_address(allowed, chain_id, token)
    if spec is None:
        raise TokenNotAllowlisted(f"token {token} is not on the allowlist for chain {chain_id}")
    t = int(now if now is not None else time.time())
    return pb.W4RomanDecree(
        version=W4ROMAN_VERSION,
        decree_id=decree_id or secrets.token_bytes(16),
        intent_class=INTENT_CLASS[c.intent_class],
        asset=ASSET[c.asset],
        priority=PRIORITY.get(c.priority, pb.PRIORITY_NORMAL),
        max_price_units=to_units(c.max_price_usdc, spec.decimals),
        expires_at_unix=t + ttl_secs,
        chain_id=chain_id,
        token_address=address_bytes(token, "token_address"),
        payer_address=address_bytes(payer, "payer_address"),
        merchant_address=address_bytes(merchant_address, "merchant_address") if merchant_address else b"",
    )


def to_binary(decree: pb.W4RomanDecree) -> bytes:
    """Canonical W4Roman bytes (field order, no defaults, no unknown fields) — what JANUS accepts."""
    return decree.SerializeToString(deterministic=True)
