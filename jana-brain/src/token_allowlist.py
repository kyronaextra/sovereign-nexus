"""Token allowlist for JANA (the Python brain).

JANA only decides WHICH approved token a decree names. It is a convenience layer: it refuses to
compile a decree for a token that is not on its list (typed `TokenNotAllowlisted`), so a typo never
leaves the building. IMPER pre-filters with its own list and JANUS is the authority (it also checks
code and decimals on chain). The three lists are configured separately; the strictest one wins.

Default: Circle USDC, the x402JANA test token, and official WETH on Arbitrum Sepolia (plus inert
mainnet USDC and WETH). There is no mainnet x402JANA entry. To change the list, point
`JANA_TOKENS_FILE` at a JSON list. A file REPLACES the default, so re-list the tokens you want to keep.

    [{"chain_id": 421614, "address": "0x75faf114eafb1BDbe2F0316DF893fd58CE46AA4d", "symbol": "USDC", "decimals": 6},
     {"chain_id": 421614, "address": "0x4D9b4ea6B9B2E629617dd3309FA90aaC6368c6Bc", "symbol": "x402JANA", "decimals": 6},
     {"chain_id": 421614, "address": "0x980B62Da83eFf3D4576C647993b0c1D7faf17c73", "symbol": "WETH", "decimals": 18}]

Rules (same as JANUS and IMPER): chain 421614 or 42161; 20-byte address; decimals in 0..=18 (exact
integer base units; 18-dec is never trimmed to 6); the symbol USDC is reserved for Circle's contract
and WETH for the official Arbitrum WETH contracts; no duplicate address or symbol per chain.
"""
from __future__ import annotations

import json
import os
import re
from dataclasses import dataclass
from pathlib import Path

ARBITRUM_SEPOLIA_CHAIN_ID = 421614
ARBITRUM_ONE_CHAIN_ID = 42161
SUPPORTED_DECIMALS = 6  # USDC / x402JANA
MIN_DECIMALS = 0
MAX_DECIMALS = 18
WETH_DECIMALS = 18
# Official Arbitrum WETH (Sepolia is live on the default list; One is inert unless JANUS allow_mainnet).
OFFICIAL_WETH = {
    ARBITRUM_SEPOLIA_CHAIN_ID: "0x980b62da83eff3d4576c647993b0c1d7faf17c73",
    ARBITRUM_ONE_CHAIN_ID: "0x82af49447d8a07e3bd95bd0d56f35241523fbab1",
}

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
    required = {"chain_id", "address", "symbol", "decimals"}
    optional = {"eip3009", "max_per_tx_units", "max_daily_units"}
    if not isinstance(entry, dict) or not required <= set(entry) or set(entry) - required - optional:
        raise AllowlistConfigError("each token needs chain_id, address, symbol, decimals (optional: eip3009, max_per_tx_units, max_daily_units)")
    chain_id, addr, sym, dec = entry["chain_id"], entry["address"], entry["symbol"], entry["decimals"]
    if isinstance(chain_id, bool) or chain_id not in (ARBITRUM_SEPOLIA_CHAIN_ID, ARBITRUM_ONE_CHAIN_ID):
        raise AllowlistConfigError(f"{sym}: chain {chain_id} is not supported (Arbitrum only)")
    if not isinstance(addr, str) or not _ADDR.match(addr) or int(addr, 16) == 0:
        raise AllowlistConfigError(f"bad address {addr!r}")
    if not isinstance(sym, str) or not _SYMBOL.match(sym):
        raise AllowlistConfigError(f"bad symbol {sym!r}")
    if isinstance(dec, bool) or not isinstance(dec, int) or dec < MIN_DECIMALS or dec > MAX_DECIMALS:
        raise AllowlistConfigError(f"{sym}: decimals {dec!r} unsupported (only {MIN_DECIMALS}..={MAX_DECIMALS}; 18-dec is not trimmed to 6)")
    return Token(chain_id, addr.lower(), sym, dec)


def validate(tokens: list[Token]) -> list[Token]:
    if not tokens:
        raise AllowlistConfigError("allowlist must not be empty")
    seen_addr, seen_sym = set(), set()
    for t in tokens:
        circle = CIRCLE_USDC.get(t.chain_id) == t.address
        if (t.symbol.lower() == "usdc") != circle:
            raise AllowlistConfigError(f"symbol USDC is reserved for Circle's USDC contract ({t.symbol} at {t.address})")
        official_weth = OFFICIAL_WETH.get(t.chain_id) == t.address
        if (t.symbol.lower() == "weth") != official_weth:
            raise AllowlistConfigError(f"symbol WETH is reserved for the official WETH contract ({t.symbol} at {t.address})")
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
    toks.extend(Token(cid, addr, "WETH", WETH_DECIMALS) for cid, addr in OFFICIAL_WETH.items())
    return toks


def load(path: str | os.PathLike | None = None) -> list[Token]:
    """The allowlist: `path` (or $JANA_TOKENS_FILE) if set, else USDC + x402JANA + official WETH."""
    path = path or os.environ.get("JANA_TOKENS_FILE", "")
    if not path:
        return default_tokens()
    try:
        raw = json.loads(Path(path).read_text(encoding="utf-8-sig"))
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
