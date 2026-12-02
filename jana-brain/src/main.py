"""JANA (The Will) — intent classification, SovereignL hook, and the CLI.

Kept minimal on purpose (Kyleigh's priority: shared-proto + JANUS first). The classifier is a
keyword STUB; SovereignL's real rules are TODO.

    python src/main.py "buy traffic data under 0.10 USDC" [--dry-run]

Transport (round 3): set NEXUS_CA_CERT (and, for mutual TLS, NEXUS_CLIENT_CERT + NEXUS_CLIENT_KEY)
to PEM file paths to dial JANUS and IMPER over TLS. Without a CA, plaintext is allowed only to a
loopback address unless NEXUS_ALLOW_INSECURE=true (a private network such as docker-compose).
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
    intent_class: str          # "purchase_data" | "purchase_service" | "unknown"
    asset: str                 # e.g. "traffic_data"
    max_price_usdc: Optional[Decimal]
    priority: str              # "low" | "normal" | "high"
    allowed: bool = True
    reason: str = ""


class SovereignLHook(Protocol):
    """SovereignL policy hook. Return the (possibly modified) classification; set allowed=False to veto."""

    def __call__(self, query: str, c: Classification) -> Classification: ...


class PassThroughSovereignL:
    """Default SovereignL hook: vetoes unclassified intents. TODO: real SovereignL rules."""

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
    """STUB keyword classifier. Swap for a model later; keep the Classification shape."""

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


def _is_loopback(addr: str) -> bool:
    host = addr.rsplit(":", 1)[0].strip("[]") if ":" in addr else addr
    if host == "localhost":
        return True
    import ipaddress
    try:
        return ipaddress.ip_address(host).is_loopback
    except ValueError:
        return False


def channel(addr: str, env=None):
    """gRPC channel to JANUS or IMPER. TLS from env PEM paths; every misconfiguration raises
    (never a silent fall-back to plaintext)."""
    import grpc

    env = os.environ if env is None else env
    ca, cert, key = env.get("NEXUS_CA_CERT", ""), env.get("NEXUS_CLIENT_CERT", ""), env.get("NEXUS_CLIENT_KEY", "")
    if bool(cert) != bool(key):
        raise ValueError("NEXUS_CLIENT_CERT and NEXUS_CLIENT_KEY must be set together")
    if not ca:
        if cert:
            raise ValueError("NEXUS_CLIENT_CERT needs NEXUS_CA_CERT")
        if not _is_loopback(addr) and env.get("NEXUS_ALLOW_INSECURE", "") != "true":
            raise ValueError(f"plaintext to non-loopback {addr}: set NEXUS_CA_CERT (or NEXUS_ALLOW_INSECURE=true on a private network)")
        return grpc.insecure_channel(addr)

    def read(p: str) -> bytes:
        with open(p, "rb") as f:
            return f.read()

    root = read(ca)
    if b"-----BEGIN CERTIFICATE-----" not in root:
        raise ValueError("NEXUS_CA_CERT holds no PEM certificate")
    creds = grpc.ssl_channel_credentials(root_certificates=root, private_key=read(key) if key else None,
                                         certificate_chain=read(cert) if cert else None)
    return grpc.secure_channel(addr, creds)


# SubmitDecree covers up to two settlements, each waiting for a receipt at confirmation depth
# (JANUS receipt_timeout_secs, default 60 s). A shorter client deadline would not stop a payment
# (JANUS finishes it regardless), it would only hide the outcome, so the default is generous.
SUBMIT_TIMEOUT_SECS = 300.0


def submit(decree: pb.W4RomanDecree, imper_addr: str, janus_addr: str, timeout: float = SUBMIT_TIMEOUT_SECS) -> pb.Receipt:
    """Register the decree with JANUS directly, then hand it to IMPER (TLS per `channel`)."""
    import nexus_pb2_grpc as pbg

    with channel(janus_addr) as jc, channel(imper_addr) as ic:
        reg = pbg.JanusStub(jc).RegisterDecree(decree, timeout=min(timeout, 30.0))
        if not reg.accepted:
            return pb.Receipt(decree_id=decree.decree_id, status=pb.SETTLEMENT_STATUS_REJECTED, reason=reg.reason,
                              message=f"JANUS refused decree: {reg.message}", chain_id=decree.chain_id)
        return pbg.ImperStub(ic).SubmitDecree(decree, timeout=timeout)


def summary(r: pb.Receipt) -> dict:
    status = pb.SettlementStatus.Name(r.status).removeprefix("SETTLEMENT_STATUS_").lower()
    # Never report a payment (or a revert) without a real tx hash. A reverted part keeps its hash
    # and is labelled `reverted`: a real tx was mined, but nothing moved.
    if status in ("confirmed", "submitted", "partial", "reverted") and not r.tx_hash:
        status = "not_sent"
    return {
        "decree_id": r.decree_id.hex(), "status": status, "reason": pb.RejectionReason.Name(r.reason),
        "tx_hash": r.tx_hash or None, "amount_units": r.amount_units, "seller_id": r.seller_id,
        "message": r.message, "symmetry_ok": r.symmetry.ok if r.HasField("symmetry") else None,
        "onchain_checked": r.symmetry.onchain_checked if r.HasField("symmetry") else None,
        "data_bytes": len(r.data),
        "glyph_trace": r.glyph_trace or None,  # Lumina trace from JANUS (display only), e.g. "S ↑ ◇ ↔ ⊛ ↑"
    }


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(prog="jana")
    ap.add_argument("query")
    ap.add_argument("--imper", default=os.environ.get("IMPER_ADDR", os.environ.get("HERMES_ADDR", "127.0.0.1:50051")))
    ap.add_argument("--janus", default=os.environ.get("JANUS_ADDR", "127.0.0.1:50052"))
    ap.add_argument("--dry-run", action="store_true", help="classify and print the decree only")
    ap.add_argument("--timeout", type=float, default=SUBMIT_TIMEOUT_SECS, help="seconds to wait for the receipt")
    a = ap.parse_args(argv)
    c = IntentClassifier().classify(a.query)
    try:
        decree = w4.compile_decree(c)
    except (ValueError, PermissionError) as e:
        # TokenNotAllowlisted / AllowlistConfigError are ValueErrors: typed, and nothing is sent.
        print(json.dumps({"error": str(e), "error_type": e.__class__.__name__, "classification": c.__dict__}, default=str))
        return 2
    if a.dry_run:
        print(json.dumps({"w4roman_hex": w4.to_binary(decree).hex(), "bytes": len(w4.to_binary(decree))}))
        return 0
    import grpc

    try:
        r = submit(decree, a.imper, a.janus, timeout=a.timeout)
    except grpc.RpcError as e:
        # Never report "not sent" when the outcome is unknown: a settlement may still complete.
        print(json.dumps({"decree_id": decree.decree_id.hex(), "status": "unknown", "error": e.code().name,
                          "message": "no receipt received; a payment may still complete. Check `janus-vault ledger-report`."},
                         indent=2))
        return 3
    print(json.dumps(summary(r), indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
