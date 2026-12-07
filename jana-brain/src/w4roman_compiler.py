from __future__ import annotations
import os
import secrets
import sys
import time
from decimal import ROUND_DOWN, Decimal
from pathlib import Path

# Sovereign Proto Pathing
_GEN = os.environ.get("NEXUS_PROTO_PY") or str(Path(__file__).resolve().parents[2] / "shared-proto" / "generated" / "python")
if _GEN not in sys.path:
    sys.path.insert(0, _GEN)

import nexus_pb2 as pb # Generated from shared-proto/nexus.proto

# Sovereign Constants
# The default must match JANUS's configured Arbitrum Sepolia USDC lane.
S_CHAIN_ID = int(os.environ.get("S_CHAIN_ID", "421614"))
USDC_DECIMALS = 6
W4ROMAN_VERSION = 1

# Vocabulary mapping
PRIORITY = {"low": pb.PRIORITY_LOW, "normal": pb.PRIORITY_NORMAL, "high": pb.PRIORITY_HIGH}
INTENT_CLASS = {"purchase_data": pb.INTENT_CLASS_PURCHASE_DATA, "purchase_service": pb.INTENT_CLASS_PURCHASE_SERVICE}
ASSET = {
    "traffic_data": pb.ASSET_CLASS_TRAFFIC_DATA,
    "weather_data": pb.ASSET_CLASS_WEATHER_DATA,
    "price_feed": pb.ASSET_CLASS_PRICE_FEED,
    "compute": pb.ASSET_CLASS_COMPUTE,
}

def usdc_to_units(amount: Decimal | str) -> int:
    d = Decimal(str(amount))
    if d <= 0:
        raise ValueError("Sovereign Error: amount must be > 0")
    q = d.quantize(Decimal(1).scaleb(-USDC_DECIMALS), rounding=ROUND_DOWN)
    if q != d:
        raise ValueError(f"USDC precision error: supports max {USDC_DECIMALS} decimals")
    return int(q.scaleb(USDC_DECIMALS))

def units_to_usdc(units: int) -> Decimal:
    return Decimal(units).scaleb(-USDC_DECIMALS)

def address_bytes(addr: str, field: str) -> bytes:
    h = addr.strip().removeprefix("0x").removeprefix("0X")
    try:
        b = bytes.fromhex(h)
    except ValueError:
        raise ValueError(f"Sovereign Error: {field} is not valid hex")
    if len(b) != 20:
        raise ValueError(f"Sovereign Error: {field} must be a 20-byte address")
    return b

def compile_decree(
    c, # Classification object
    *,
    token_address: str | None = None,
    payer_address: str | None = None,
    merchant_address: str | None = None,
    chain_id: int | None = None,
    ttl_secs: int = 600,
    now: float | None = None,
    decree_id: bytes | None = None,
) -> pb.W4RomanDecree:
    # SovereignL Veto check
    if not c.allowed:
        raise PermissionError(f"SovereignL Veto: {c.reason}")
    
    if c.max_price_usdc is None:
        raise ValueError("Sovereign Error: max price is required for decree compilation")
    
    if c.intent_class not in INTENT_CLASS or c.asset not in ASSET:
        raise ValueError("Vocabulary Error: intent class or asset not supported by W4Roman")

    # Resolve addresses from environment if not provided
    token = token_address or os.environ.get("USDC_CONTRACT_ADDRESS", "")
    payer = payer_address or os.environ.get("JANA_PAYER_ADDRESS", "")
    
    if not token: raise ValueError("Sovereign Error: USDC_CONTRACT_ADDRESS missing")
    if not payer: raise ValueError("Sovereign Error: JANA_PAYER_ADDRESS missing")

    t = int(now if now is not None else time.time())

    return pb.W4RomanDecree(
        version=W4ROMAN_VERSION,
        decree_id=decree_id or secrets.token_bytes(16),
        intent_class=INTENT_CLASS[c.intent_class],
        asset=ASSET[c.asset],
        priority=PRIORITY.get(c.priority, pb.PRIORITY_NORMAL),
        max_price_units=usdc_to_units(c.max_price_usdc),
        expires_at_unix=t + ttl_secs,
        chain_id=chain_id or S_CHAIN_ID,
        token_address=address_bytes(token, "token_address"),
        payer_address=address_bytes(payer, "payer_address"),
        merchant_address=address_bytes(merchant_address, "merchant_address") if merchant_address else b"",
    )

def to_binary(decree: pb.W4RomanDecree) -> bytes:
    return decree.SerializeToString(deterministic=True)