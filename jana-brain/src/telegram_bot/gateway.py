"""JANA -> Nexus gateway hookup. JANA never signs: it compiles a W4Roman decree and submits it through the
existing path (JANUS.RegisterDecree directly, then IMPER/HERMES.SubmitDecree). JANUS verifies (symmetry +
mandatory on-chain check) and is the only tier that can sign, and only if JANUS_SETTLEMENT_ENABLED is on.

The W4Roman vocabulary has no "transfer" intent yet, so a send rides the purchase path with a pinned
merchant (the destination) and a loopback payee gateway (payee.py) quoting that destination. See docs.
"""
from __future__ import annotations

import json
import os
import subprocess
import sys
import tomllib
from dataclasses import dataclass
from decimal import Decimal
from pathlib import Path
from typing import Any, Callable

_SRC = str(Path(__file__).resolve().parents[1])
if _SRC not in sys.path:
    sys.path.insert(0, _SRC)

import main as jana_cli  # noqa: E402  (jana-brain/src/main.py: classifier, submit(), summary())
import w4roman_compiler as w4  # noqa: E402

from .config import ARBITRUM_SEPOLIA_CHAIN_ID, X402JANA_ADDRESS, BotConfig  # noqa: E402
from .payee import PayeeIntent, PayeeRegistry  # noqa: E402

SEND_CLASSIFICATION = ("purchase_data", "price_feed")  # placeholder vocabulary entry, see module docstring


@dataclass
class SendOutcome:
    status: str                 # not_sent | rejected | submitted | confirmed | partial | reverted | unknown | error
    summary: dict[str, Any]
    counted: bool               # does this attempt count against the daily cap


class JanaGateway:
    def __init__(self, cfg: BotConfig, registry: PayeeRegistry, submit: Callable | None = None, runner: Callable | None = None):
        self.cfg = cfg
        self.registry = registry
        self._submit = submit or jana_cli.submit
        self._run = runner or subprocess.run

    # ---- send ----
    def send(self, to_addr: str, units: int, decimals: int = 6) -> SendOutcome:
        amount = Decimal(units).scaleb(-decimals)
        c = jana_cli.Classification(intent_class=SEND_CLASSIFICATION[0], asset=SEND_CLASSIFICATION[1], max_price_usdc=amount, priority="normal")
        decree = w4.compile_decree(c, token_address=X402JANA_ADDRESS, payer_address=self.cfg.payer_address, merchant_address=to_addr,
                                   chain_id=ARBITRUM_SEPOLIA_CHAIN_ID, ttl_secs=600)
        dh = decree.decree_id.hex()
        doc = json.dumps({"kind": "jana.payment-intent", "decree": dh, "to": to_addr.lower(), "units": units, "token": X402JANA_ADDRESS},
                         sort_keys=True, separators=(",", ":")).encode()
        self.registry.register(dh, PayeeIntent(pay_to=to_addr.lower(), units=units, token=X402JANA_ADDRESS, data=doc))
        try:
            try:
                r = self._submit(decree, self.cfg.imper_addr, self.cfg.janus_addr)
            except Exception as e:  # grpc.RpcError etc. The outcome is unknown: a payment may still complete.
                code = getattr(e, "code", None)
                name = code().name if callable(code) else e.__class__.__name__
                return SendOutcome("unknown", {"decree_id": dh, "status": "unknown", "error": name, "tx_hash": None, "glyph_trace": None,
                                               "message": "no receipt received; a payment may still complete. Check /payments."}, counted=True)
            s = jana_cli.summary(r)
            # Truth rule: nothing is "sent" without a real tx hash (summary() already enforces it).
            moved = s["status"] in ("confirmed", "submitted", "partial", "reverted")
            return SendOutcome(s["status"], s, counted=moved)
        finally:
            self.registry.forget(dh)

    # ---- status / ledger ----
    def probe(self, addr: str, timeout: float = 2.0) -> bool:
        try:
            import grpc
            with jana_cli.channel(addr) as ch:
                grpc.channel_ready_future(ch).result(timeout=timeout)
            return True
        except Exception:
            return False

    def janus_config(self) -> dict:
        if not self.cfg.janus_config:
            return {}
        try:
            with open(self.cfg.janus_config, "rb") as f:
                return tomllib.load(f)
        except Exception:
            return {}

    def settlement_state(self) -> tuple[str, str]:
        """(ON|OFF|UNKNOWN, where the bot got it). JANUS itself is the authority."""
        env = self.cfg.settlement_hint
        if env in ("true", "1", "yes", "on"):
            return "ON", "JANUS_SETTLEMENT_ENABLED"
        if env in ("false", "0", "no", "off"):
            return "OFF", "JANUS_SETTLEMENT_ENABLED"
        conf = self.janus_config()
        if "settlement_enabled" in conf:
            return ("ON" if conf["settlement_enabled"] else "OFF"), "janus config"
        return "UNKNOWN", "not configured in the bot"

    def mainnet_allowed(self) -> bool:
        return bool(self.janus_config().get("allow_mainnet", False))

    def ledger_report(self) -> tuple[list[dict], str | None]:
        """Open parts from `janus-vault ledger-report` (read-only). Returns (rows, note)."""
        if not self.cfg.janus_bin or not os.path.exists(self.cfg.janus_bin):
            return [], "janus-vault binary not configured"
        if not os.path.exists(self.cfg.janus_db):
            return [], "no JANUS ledger yet"
        try:
            p = self._run([self.cfg.janus_bin, "ledger-report", "--db", self.cfg.janus_db], capture_output=True, text=True, timeout=15)
            data = json.loads(p.stdout)
            return list(data.get("open_parts", [])), None
        except Exception as e:
            return [], f"ledger-report failed ({e.__class__.__name__})"
