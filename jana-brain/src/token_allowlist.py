"""Token allowlist for JANA (the Python brain).

JANA only decides WHICH approved token a decree names. It is a convenience layer: it refuses to
compile a decree for a token that is not on its list (typed `TokenNotAllowlisted`), so a typo never
leaves the building. IMPER pre-filters with its own list and JANUS is the authority (it also checks
code and decimals on chain). The three lists are configured separately; the strictest one wins.

Default: Circle USDC and the x402JANA test token on Arbitrum Sepolia (plus inert mainnet USDC).
There is no mainnet x402JANA entry. To change the list, point `JANA_TOKENS_FILE` at a JSON list.
A file REPLACES the default, so list USDC and x402JANA again to keep them:

    [{"chain_id": 421614, "address": "0x75faf114eafb1BDbe2F0316DF893fd58CE46AA4d", "symbol": "USDC", "decimals": 6},
     {"chain_id": 421614, "address": "0x4D9b4ea6B9B2E629617dd3309FA90aaC6368c6Bc", "symbol": "x402JANA", "decimals": 6}]

Rules (same as JANUS and IMPER): chain 421614 or 42161; 20-byte address; decimals must be 6; the
symbol USDC is reserved for Circle's contract; no duplicate address or symbol per chain.
"""
from __future__ import annotations

import json
import os
import re
from dataclasses import dataclass
from pathlib import Path

ARBITRUM_SEPOLIA_CHAIN_ID = 421614
ARBITRUM_ONE_CHAIN_ID = 42161
SUPPORTED_DECIMALS = 6

CIRCLE_USDC = {
    ARBITRUM_SEPOLIA_CHAIN_ID: "0x75faf114eafb1bdbe2f0316df893fd58ce46aa4d",
    ARBITRUM_ONE_CHAIN_ID: "0xaf88d065e77c8cc2239327c5edb3a432268e5831",
}
# x402JANA test token, Arbitrum Sepolia only (no mainnet entry).
X402JANA_SEPOLIA = "0x4d9b4ea6b9b2e629617dd3309fa90aac6368c6bc"

_ADDR = re.compile(r"^0x[0-9a-fA-F]{40}$")
_SYMBOL = re.compile(r"^[A-Za-z0-9._-]{1,32}$")


class TokenNotAllowlisted(ValueError):
    """The token is not on the allowlist for this chain (mirrors the TOKEN_NOT_ALLOWLISTED reason)."""


class AllowlistConfigError(ValueError):
    """The allowlist config is invalid. Fail closed: nothing is compiled."""


@dataclass(frozen=True)
class Token:
    chain_id: int
    address: str  # lowercase 0x + 40 hex
    symbol: str
    decimals: int


def _parse(entry: dict) -> Token:
    if not isinstance(entry, dict) or set(entry) != {"chain_id", "address", "symbol", "decimals"}:
        raise AllowlistConfigError("each token needs exactly chain_id, address, symbol, decimals")
    chain_id, addr, sym, dec = entry["chain_id"], entry["address"], entry["symbol"], entry["decimals"]
    if isinstance(chain_id, bool) or chain_id not in (ARBITRUM_SEPOLIA_CHAIN_ID, ARBITRUM_ONE_CHAIN_ID):
        raise AllowlistConfigError(f"{sym}: chain {chain_id} is not supported (Arbitrum only)")
    if not isinstance(addr, str) or not _ADDR.match(addr) or int(addr, 16) == 0:
        raise AllowlistConfigError(f"bad address {addr!r}")
    if not isinstance(sym, str) or not _SYMBOL.match(sym):
        raise AllowlistConfigError(f"bad symbol {sym!r}")
    if isinstance(dec, bool) or dec != SUPPORTED_DECIMALS:
        raise AllowlistConfigError(f"{sym}: decimals {dec!r} unsupported (only {SUPPORTED_DECIMALS})")
    return Token(chain_id, addr.lower(), sym, dec)


def validate(tokens: list[Token]) -> list[Token]:
    if not tokens:
        raise AllowlistConfigError("allowlist must not be empty")
    seen_addr, seen_sym = set(), set()
    for t in tokens:
        circle = CIRCLE_USDC.get(t.chain_id) == t.address
        if (t.symbol.lower() == "usdc") != circle:
            raise AllowlistConfigError(f"symbol USDC is reserved for Circle's USDC contract ({t.symbol} at {t.address})")
        if (t.chain_id, t.address) in seen_addr:
            raise AllowlistConfigError(f"{t.address} listed twice for chain {t.chain_id}")
        if (t.chain_id, t.symbol.lower()) in seen_sym:
            raise AllowlistConfigError(f"symbol {t.symbol} used by two tokens on chain {t.chain_id}")
        seen_addr.add((t.chain_id, t.address))
        seen_sym.add((t.chain_id, t.symbol.lower()))
    return tokens


def default_tokens() -> list[Token]:
    toks = [Token(cid, addr, "USDC", SUPPORTED_DECIMALS) for cid, addr in CIRCLE_USDC.items()]
    toks.append(Token(ARBITRUM_SEPOLIA_CHAIN_ID, X402JANA_SEPOLIA, "x402JANA", SUPPORTED_DECIMALS))
    return toks


def load(path: str | os.PathLike | None = None) -> list[Token]:
    """The allowlist: `path` (or $JANA_TOKENS_FILE) if set, else USDC + x402JANA on Sepolia."""
    path = path or os.environ.get("JANA_TOKENS_FILE", "")
    if not path:
        return default_tokens()
    try:
        raw = json.loads(Path(path).read_text())
    except (OSError, json.JSONDecodeError) as e:
        raise AllowlistConfigError(f"cannot read token allowlist: {e.__class__.__name__}") from e
    if not isinstance(raw, list):
        raise AllowlistConfigError("token allowlist must be a JSON list")
    return validate([_parse(e) for e in raw])


def find_by_address(tokens: list[Token], chain_id: int, address: str) -> Token | None:
    a = address.strip().lower()
    return next((t for t in tokens if t.chain_id == chain_id and t.address == a), None)


def find_by_symbol(tokens: list[Token], chain_id: int, symbol: str) -> Token | None:
    s = symbol.strip().lower()
    return next((t for t in tokens if t.chain_id == chain_id and t.symbol.lower() == s), None)
