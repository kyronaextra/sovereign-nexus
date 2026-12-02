"""JANA (The Will) — intent classification, SovereignL hook, and the CLI.

Kept minimal on purpose (Kyleigh's priority: shared-proto + JANUS first). The classifier is a
keyword STUB; SovereignL's real rules are TODO.

    python src/main.py "buy traffic data under 0.10 USDC" [--dry-run]

TLS: set NEXUS_CA_CERT / NEXUS_CLIENT_CERT / NEXUS_CLIENT_KEY (file paths) to dial over mTLS.
Without them the channels are plaintext (loopback / tests only).
"""
from __future__ import annotations

import argparse
import json
import os
import re
import sys
from dataclasses import dataclass, replace
from decimal import Decimal
from typing import Optional, Protocol

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import w4roman_compiler as w4  # noqa: E402
from w4roman_compiler import pb  # noqa: E402


@dataclass(frozen=True)
class Classification:
    intent_class: str
    asset: str
    max_price_usdc: Optional[Decimal]
    priority: str
    allowed: bool = True
    reason: str = ""


class SovereignLHook(Protocol):
    def __call__(self, query: str, c: Classification) -> Classification: ...


class PassThroughSovereignL:
    def __call__(self, query: str, c: Classification) -> Classification:
        if c.intent_class == "unknown":
            return replace(c, allowed=False, reason="SovereignL: unclassified intent")
        return c


_ASSETS = {
    "traffic_data": ("traffic",),
    "weather_data": ("weather", "forecast"),
    "price_feed": ("price feed", "prices", "quote"),
    "compute": ("gpu", "compute", "inference"),
}
_SERVICE_ASSETS = {"compute"}
_PRICE = re.compile(r"(?:\$|under|max|<=?|up to)\s*\$?\s*(\d+(?:\.\d{1,6})?)\s*(?:usdc|usd|\$)?", re.I)
_PRICE_USDC = re.compile(r"(\d+(?:\.\d{1,6})?)\s*usdc", re.I)


class IntentClassifier:
    def __init__(self, sovereign_l: Optional[SovereignLHook] = None):
        self.sovereign_l = sovereign_l or PassThroughSovereignL()

    def classify(self, query: str) -> Classification:
        q = query.lower()
        asset = next((a for a, kws in _ASSETS.items() if any(k in q for k in kws)), "")
        wants = any(w in q for w in ("buy", "get", "need", "purchase", "fetch", "rent"))
        ic = ("purchase_service" if asset in _SERVICE_ASSETS else "purchase_data") if asset and wants else "unknown"
        m = _PRICE_USDC.search(query) or _PRICE.search(query)
        price = Decimal(m.group(1)) if m else None
        prio = "high" if any(w in q for w in ("urgent", "asap", "now", "high priority")) else (
            "low" if "whenever" in q or "low priority" in q else "normal")
        return self.sovereign_l(query, Classification(intent_class=ic, asset=asset, max_price_usdc=price, priority=prio))


def _channel(addr: str):
    import grpc

    ca = os.environ.get("NEXUS_CA_CERT", "")
    if ca:
        with open(ca, "rb") as f:
            root = f.read()
        cert = key = None
        cc, ck = os.environ.get("NEXUS_CLIENT_CERT", ""), os.environ.get("NEXUS_CLIENT_KEY", "")
        if cc and ck:
            with open(cc, "rb") as f:
                cert = f.read()
            with open(ck, "rb") as f:
                key = f.read()
        creds = grpc.ssl_channel_credentials(root_certificates=root, private_key=key, certificate_chain=cert)
        return grpc.secure_channel(addr, creds)
    return grpc.insecure_channel(addr)


def submit(decree: pb.W4RomanDecree, imper_addr: str, janus_addr: str, timeout: float = 30.0) -> pb.Receipt:
    """Register the decree with JANUS directly, then hand it to IMPER."""
    import nexus_pb2_grpc as pbg

    with _channel(janus_addr) as jc, _channel(imper_addr) as ic:
        reg = pbg.JanusStub(jc).RegisterDecree(decree, timeout=timeout)
        if not reg.accepted:
            return pb.Receipt(decree_id=decree.decree_id, status=pb.SETTLEMENT_STATUS_REJECTED, reason=reg.reason,
                              message=f"JANUS refused decree: {reg.message}", chain_id=decree.chain_id)
        return pbg.ImperStub(ic).SubmitDecree(decree, timeout=timeout)


def summary(r: pb.Receipt) -> dict:
    status = pb.SettlementStatus.Name(r.status).removeprefix("SETTLEMENT_STATUS_").lower()
    if status in ("confirmed", "submitted", "partial") and not r.tx_hash:
        status = "not_sent"
    return {
        "decree_id": r.decree_id.hex(), "status": status, "reason": pb.RejectionReason.Name(r.reason),
        "tx_hash": r.tx_hash or None, "amount_units": r.amount_units, "seller_id": r.seller_id,
        "message": r.message, "symmetry_ok": r.symmetry.ok if r.HasField("symmetry") else None,
        "onchain_checked": r.symmetry.onchain_checked if r.HasField("symmetry") else None,
        "data_bytes": len(r.data),
    }


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(prog="jana")
    ap.add_argument("query")
    ap.add_argument("--imper", default=os.environ.get("IMPER_ADDR", os.environ.get("HERMES_ADDR", "127.0.0.1:50051")))
    ap.add_argument("--janus", default=os.environ.get("JANUS_ADDR", "127.0.0.1:50052"))
    ap.add_argument("--dry-run", action="store_true", help="classify and print the decree only")
    a = ap.parse_args(argv)
    c = IntentClassifier().classify(a.query)
    try:
        decree = w4.compile_decree(c)
    except (ValueError, PermissionError) as e:
        print(json.dumps({"error": str(e), "classification": c.__dict__}, default=str))
        return 2
    if a.dry_run:
        print(json.dumps({"w4roman_hex": w4.to_binary(decree).hex(), "bytes": len(w4.to_binary(decree))}))
        return 0
    print(json.dumps(summary(submit(decree, a.imper, a.janus)), indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
