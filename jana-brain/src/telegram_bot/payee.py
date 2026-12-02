"""Loopback x402 gateway the bot runs for IMPER/HERMES to talk to.

Two roles, both HTTP 402 in the same simplified wire format as imper-command/internal/handshake.go:

  GET /asset/<asset>   SEND side. IMPER's static seller entry points here. The request carries
                       X-Intent-Id = the decree id; we only answer for decrees the bot itself registered
                       after an owner Confirm (`PayeeRegistry`), quoting payTo = the destination the
                       owner confirmed. With X-PAYMENT we return the intent document (the bytes the
                       commitment covers). JANUS has already verified and, if enabled, confirmed the payment.
  GET /pay/<id>        RECEIVE side. A 402 challenge for a request created by /receive (payTo = JANA's own
                       address). With X-PAYMENT the tx is checked on chain (read-only) before 200.

Binds to 127.0.0.1 only. It is never exposed by the Mini App tunnel (that serves a different port).
"""
from __future__ import annotations

import base64
import hashlib
import json
import re
import threading
from dataclasses import dataclass
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from typing import Callable

from .config import ARBITRUM_SEPOLIA_CHAIN_ID

TX_RE = re.compile(r"^0x[0-9a-fA-F]{64}$")
NETWORK = "arbitrum-sepolia"


def sha256_hex(b: bytes) -> str:
    return hashlib.sha256(b).hexdigest()


def payment_required(amount_units: int, pay_to: str, token: str, resource: str, commitment: str, two_part: bool, description: str) -> dict:
    """The 402 body (field names match imper.PaymentRequired)."""
    return {
        "x402Version": 1,
        "accepts": [{
            "scheme": "exact", "network": NETWORK, "chainId": ARBITRUM_SEPOLIA_CHAIN_ID,
            "maxAmountRequired": str(amount_units), "payTo": pay_to, "asset": token, "resource": resource,
            "maxTimeoutSeconds": 60,
            "extra": {"sha256": commitment, "twoPart": two_part, "description": description},
        }],
    }


@dataclass(frozen=True)
class PayeeIntent:
    pay_to: str
    units: int
    token: str
    data: bytes

    @property
    def commitment(self) -> str:
        return sha256_hex(self.data)


class PayeeRegistry:
    def __init__(self):
        self._m: dict[str, PayeeIntent] = {}
        self._lock = threading.Lock()

    def register(self, decree_hex: str, intent: PayeeIntent) -> None:
        with self._lock:
            self._m[decree_hex.lower()] = intent

    def get(self, decree_hex: str) -> PayeeIntent | None:
        with self._lock:
            return self._m.get(decree_hex.lower())

    def forget(self, decree_hex: str) -> None:
        with self._lock:
            self._m.pop(decree_hex.lower(), None)


def decode_payment(h: str) -> dict | None:
    try:
        p = json.loads(base64.b64decode(h, validate=True))
    except Exception:
        return None
    return p if isinstance(p, dict) and TX_RE.match(str(p.get("txHash", ""))) else None


def make_handler(registry: PayeeRegistry, receive_check: Callable[[str, str], tuple[bool, dict | None]], get_request: Callable[[str], dict | None]):
    class H(BaseHTTPRequestHandler):
        server_version = "jana-payee/1"

        def log_message(self, *a):  # never log request lines (they carry intent ids)
            pass

        def _send(self, code: int, body: bytes, ctype="application/json"):
            self.send_response(code)
            self.send_header("Content-Type", ctype)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def _json(self, code: int, obj):
            self._send(code, json.dumps(obj).encode())

        def do_GET(self):
            path = self.path.split("?", 1)[0]
            pay_hdr = self.headers.get("X-PAYMENT", "")
            if path.startswith("/asset/"):
                intent = registry.get(self.headers.get("X-Intent-Id", ""))
                if intent is None:
                    return self._json(404, {"error": "unknown intent"})
                if not pay_hdr:
                    return self._json(402, payment_required(intent.units, intent.pay_to, intent.token, path, intent.commitment, True, "jana payment intent"))
                if decode_payment(pay_hdr) is None:
                    return self._json(402, {"error": "invalid payment"})
                return self._send(200, intent.data)
            if path.startswith("/pay/"):
                rid = path[len("/pay/"):]
                req = get_request(rid)
                if req is None:
                    return self._json(404, {"error": "unknown request"})
                if not pay_hdr:
                    fee_units = int(req["fee_units"] or 0) if req.get("fee_units") is not None else 0
                    if fee_units and req.get("fee_to"):
                        seller_units = int(req["seller_units"] or (req["amount_units"] - fee_units))
                        body = {"x402Version": 1, "accepts": [
                            payment_required(seller_units, req["pay_to"], req["token"], path, req["commitment"], False, "seller payout")["accepts"][0],
                            payment_required(fee_units, req["fee_to"], req["token"], path, req["commitment"], False, "platform fee")["accepts"][0],
                        ]}
                        return self._json(402, body)
                    return self._json(402, payment_required(req["amount_units"], req["pay_to"], req["token"], path, req["commitment"], False, "jana payment request"))
                p = decode_payment(pay_hdr)
                if p is None:
                    return self._json(402, {"error": "invalid payment"})
                ok, _ = receive_check(rid, p["txHash"])
                if not ok:
                    return self._json(402, {"error": "payment not verified on chain"})
                return self._send(200, bytes(req["payload"]))
            self._json(404, {"error": "not found"})

    return H


class PayeeServer:
    def __init__(self, host: str, port: int, registry: PayeeRegistry, receive_check, get_request):
        if host not in ("127.0.0.1", "localhost", "::1"):
            raise ValueError("the payee gateway only binds to loopback")
        self.httpd = ThreadingHTTPServer((host, port), make_handler(registry, receive_check, get_request))
        self.port = self.httpd.server_address[1]
        self._t = threading.Thread(target=self.httpd.serve_forever, daemon=True, name="jana-payee")

    def start(self):
        self._t.start()
        return self

    def stop(self):
        self.httpd.shutdown()
        self.httpd.server_close()
