"""JANA's conversational layer: Venice AI (OpenAI-compatible chat/completions). Text in, text out. Nothing else.

Hard rules (enforced in code, tested):
  * The model gets NO tools and NO access to the service: its output is only ever displayed. It cannot send,
    receive, change a cap or touch settlement. At most it may *suggest* one `/send 0xADDR AMOUNT` line; the bot
    shows a "Prepare" button that runs the normal parse + caps + allowlist, and the owner still has to press Confirm.
  * Only the owner's own chat text goes out (no balances, addresses of the hot wallet, ledger, keys or env).
    Messages that look like a secret (private key, bot token, API key, recovery phrase) are NOT forwarded.
  * The key (VENICE_API_KEY) is never logged or echoed; errors report only the exception class.
"""
from __future__ import annotations

import json
import re
import time
import urllib.request
from collections import deque
from typing import Callable

from .config import Redactor

BASE_URL = "https://api.venice.ai/api/v1"
DEFAULT_MODEL = "llama-3.3-70b"
MAX_REPLY_CHARS = 1500
HISTORY_TURNS = 6
MAX_USER_CHARS = 1000

PERSONA = (
    "You are JANA, the payment brain of the Sovereign Nexus (the ZP2P x402 protocol). You are chatting with your owner "
    "in Telegram. Everything runs on testnet only (Arbitrum Sepolia, the x402JANA test token); nothing here is real money. "
    "You cannot send money, receive money, change settings or see keys: you only talk. The owner uses commands for actions: "
    "/balance, /receive <amount>, /payments, /send <0xaddress> <amount>, /status, /price [symbol|polymarket <slug>]. Sends always need the owner to press Confirm. /price is read-only (you cannot fetch or trade). "
    "If the owner clearly wants to send, you may suggest exactly one line in the form `/send 0xADDRESS AMOUNT`, using only an "
    "address and amount the owner typed, and say it still needs their Confirm. Never claim a payment was sent, received or "
    "settled. Never ask for private keys, seed or recovery words, passwords or API keys, and tell the owner not to share them. "
    "Be brief, warm and plain."
)

_HEX64 = re.compile(r"(?<![0-9a-fA-F])(?:0x)?[0-9a-fA-F]{64}(?![0-9a-fA-F])")
_TG = re.compile(r"(?<!\d)\d{6,}:[A-Za-z0-9_-]{30,}")
_APIKEY = re.compile(r"\b(?:sk|vk|key|VENICE)[-_][A-Za-z0-9_-]{20,}\b|\b[A-Za-z0-9_-]{40,}\b")
_SUGGEST = re.compile(r"^\s*`?(/send\s+(0x[0-9a-fA-F]{40})\s+(\d{1,9}(?:\.\d{1,6})?))`?\s*$", re.M)


def looks_secret(text: str, redact: Redactor | None = None) -> bool:
    """True if the text should never leave the box."""
    if redact is not None and redact(text) != text:
        return True
    plain = re.sub(r"0x[0-9a-fA-F]{40}(?![0-9a-fA-F])", "", text)     # public 0x addresses are fine to discuss
    if _HEX64.search(plain) or _TG.search(plain) or _APIKEY.search(plain):
        return True
    words = re.findall(r"[A-Za-z]+", text)
    if len(words) >= 12 and len(words) == len(text.split()) and all(3 <= len(w) <= 8 and w.islower() for w in words) and len(words) in (12, 15, 18, 21, 24):
        return True   # looks like a BIP-39 recovery phrase
    return False


def extract_suggestion(reply: str) -> tuple[str, str] | None:
    """The first validated `/send 0xADDR AMOUNT` line in the model's reply, as (address, amount). Display-only."""
    m = _SUGGEST.search(reply or "")
    return (m.group(2), m.group(3)) if m else None


Transport = Callable[[str, dict, dict, float], dict]


def http_transport(url: str, headers: dict, body: dict, timeout: float) -> dict:
    req = urllib.request.Request(url, data=json.dumps(body).encode(), headers=headers)
    with urllib.request.urlopen(req, timeout=timeout) as r:  # noqa: S310 (fixed https endpoint)
        return json.loads(r.read(1 << 20))


class ChatUnavailable(Exception):
    """Venice could not answer. Carries no URL, key or response body."""


class VeniceChat:
    def __init__(self, api_key: str, model: str = DEFAULT_MODEL, base_url: str = BASE_URL, transport: Transport | None = None,
                 redact: Redactor | None = None, per_hour: int = 30, now=time.time):
        self._key, self.model, self.base_url = api_key, model or DEFAULT_MODEL, base_url.rstrip("/")
        self._transport = transport or http_transport
        self.redact = redact or Redactor()
        self.redact.add(api_key)
        self._hist: deque = deque(maxlen=HISTORY_TURNS * 2)
        self._calls: deque = deque()
        self._per_hour, self._now = per_hour, now

    @property
    def enabled(self) -> bool:
        return bool(self._key)

    def ask(self, text: str) -> str:
        """Blocking. Returns the model's text, redacted and trimmed. Raises ChatUnavailable on any failure."""
        t = self._now()
        while self._calls and self._calls[0] < t - 3600:
            self._calls.popleft()
        if len(self._calls) >= self._per_hour:
            raise ChatUnavailable("rate limit")
        self._calls.append(t)
        messages = [{"role": "system", "content": PERSONA}, *self._hist, {"role": "user", "content": text[:MAX_USER_CHARS]}]
        body = {"model": self.model, "messages": messages, "max_tokens": 400, "temperature": 0.6,
                "venice_parameters": {"include_venice_system_prompt": False}}
        try:
            resp = self._transport(f"{self.base_url}/chat/completions", {"Authorization": f"Bearer {self._key}", "Content-Type": "application/json"}, body, 30.0)
            out = str(resp["choices"][0]["message"]["content"]).strip()
        except Exception as e:
            raise ChatUnavailable(e.__class__.__name__) from None
        if not out:
            raise ChatUnavailable("empty")
        out = self.redact(out)[:MAX_REPLY_CHARS]
        self._hist.append({"role": "user", "content": text[:MAX_USER_CHARS]})
        self._hist.append({"role": "assistant", "content": out})
        return out
