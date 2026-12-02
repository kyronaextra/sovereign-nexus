"""Read-only price client for the IMPER/HERMES feed, plus /price formatting.

Payments never go through this module. A stale or failed quote is never shown as live.
"""
from __future__ import annotations

import json
import os
import urllib.error
import urllib.parse
import urllib.request
from datetime import datetime, timezone
from zoneinfo import ZoneInfo

from . import coinbase_snapshot as cb_snap

DEFAULT_URL = "http://127.0.0.1:57053"
PT = ZoneInfo("America/Los_Angeles")
TIMEOUT = 8.0

USAGE = "Usage: /price [symbol|polymarket <slug>]\nSymbols: ETH, BTC, USDC, SOL, JITOSOL, VVV, WETH, x402JANA."


def can_view_prices(svc, user_id) -> bool:
    """Owner and authorized sellers only. Uses Service.role / is_seller. This never grants /send."""
    if user_id is None:
        return False
    role = getattr(svc, "role", None)
    if callable(role):
        return role(user_id) in ("owner", "seller")
    if getattr(svc, "is_owner", lambda _uid: False)(user_id):
        return True
    is_seller = getattr(svc, "is_seller", None)
    return callable(is_seller) and bool(is_seller(user_id))


class PriceError(Exception):
    pass


class PriceClient:
    def __init__(self, base_url: str | None = None, opener=None, timeout: float = TIMEOUT):
        self.base_url = (base_url or os.environ.get("HERMES_PRICES_URL") or DEFAULT_URL).rstrip("/")
        self.opener = opener
        self.timeout = timeout

    def fetch(self, symbol: str | None = None, slug: str | None = None) -> dict:
        q: dict[str, str] = {}
        if slug:
            q["source"] = "polymarket"
            q["slug"] = slug
        elif symbol:
            q["symbol"] = symbol
        url = self.base_url + "/prices"
        if q:
            url += "?" + urllib.parse.urlencode(q)
        req = urllib.request.Request(url, headers={"Accept": "application/json", "User-Agent": "JANA-bot/prices-readonly"})
        try:
            if self.opener:
                resp = self.opener.open(req, timeout=self.timeout)
                raw = resp.read()
            else:
                with urllib.request.urlopen(req, timeout=self.timeout) as resp:
                    raw = resp.read()
        except urllib.error.HTTPError as e:
            raise PriceError(f"price feed HTTP {e.code}") from e
        except urllib.error.URLError as e:
            raise PriceError("price feed is unavailable (gateway prices endpoint is down)") from e
        except TimeoutError as e:
            raise PriceError("price feed timed out") from e
        try:
            data = json.loads(raw.decode("utf-8"))
        except (UnicodeDecodeError, json.JSONDecodeError) as e:
            raise PriceError("price feed returned invalid JSON") from e
        if not isinstance(data, dict):
            raise PriceError("price feed returned invalid JSON")
        return data


def parse_args(args: list[str]) -> tuple[str | None, str | None]:
    """Return (symbol, slug). Raises ValueError with USAGE on bad input."""
    if not args:
        return None, None
    if args[0].lower() == "polymarket":
        if len(args) != 2 or not args[1].strip():
            raise ValueError(USAGE)
        slug = args[1].strip()
        if not _valid_slug(slug):
            raise ValueError("That does not look like a Polymarket slug. " + USAGE)
        return None, slug
    if len(args) != 1:
        raise ValueError(USAGE)
    return args[0].strip(), None


def _valid_slug(s: str) -> bool:
    return 1 <= len(s) <= 200 and all(c.isalnum() or c in "-_" for c in s)


def format_report(report: dict, balances: str | None = None) -> str:
    quotes = report.get("quotes") or []
    health = report.get("health") or []
    lines = ["Price quotes (read-only, no trading)", ""]
    if balances:
        lines.append(balances)
        lines.append("")
    if not quotes:
        lines.append("No quotes returned.")
    for q in quotes:
        lines.append(_format_quote(q if isinstance(q, dict) else {}))
        lines.append("")
    lines.append(_format_health(health))
    return "\n".join(lines).rstrip()


def _format_quote(q: dict) -> str:
    src = q.get("source") or "unknown"
    sym = q.get("symbol") or ""
    inst = (q.get("instrument") or "").strip()
    status = q.get("status") or ""
    live = bool(q.get("live")) and status == "ok" and not q.get("stale")
    when = _when(q)
    source_label = {
        "coinbase": "Coinbase",
        "polymarket": "Polymarket Gamma",
        "arbitrum": "Arbitrum One (Uniswap v3)",
        "x402jana": "x402JANA",
        "robinhood": "Robinhood",
    }.get(src, src)

    if live:
        tag = "LIVE"
        price = _price_line(q)
        head = f"{sym or inst}: {price}" if price else (inst or sym or src)
        extra = f" · block {q['block']}" if q.get("block") else ""
        if inst and inst not in head:
            line = f"{head}\n  {inst}\n  {tag} · {source_label} · {when}{extra}"
        else:
            line = f"{head}\n  {tag} · {source_label} · {when}{extra}"
        return line + _detail_suffix(q, live=True)

    # Never present stale or failed quotes as live.
    if q.get("stale") or status == "stale":
        price = _price_line(q)
        last = price + "  " if price else ""
        return (
            f"{sym or inst}: {last}STALE, not a live price\n"
            f"  last successful quote · {source_label} · {when}\n"
            f"  {_safe_detail(q)}"
        ).rstrip()

    label = {
        "needs_connector": "unavailable (needs connector/account)",
        "no_market": "no market price",
        "unavailable": "unavailable",
        "error": "unavailable",
    }.get(status, "unavailable")
    title = inst or sym or src
    return f"{title}: {label}\n  {source_label} · {_safe_detail(q)}".rstrip()


def _price_line(q: dict) -> str:
    outcomes = q.get("outcomes") or []
    if outcomes:
        parts = []
        for o in outcomes:
            if isinstance(o, dict) and o.get("name") is not None:
                parts.append(f"{o.get('name')} {o.get('price', '?')}")
        return " / ".join(parts)
    price = q.get("price")
    if not price:
        return ""
    cur = q.get("currency") or ""
    return f"{price} {cur}".strip()


def _parse_time(raw) -> datetime | None:
    if not raw or str(raw).startswith("0001-01-01"):
        return None
    try:
        t = datetime.fromisoformat(str(raw).replace("Z", "+00:00"))
        if t.tzinfo is None:
            t = t.replace(tzinfo=timezone.utc)
        if t.year < 2000:
            return None
        return t
    except (TypeError, ValueError, OverflowError, OSError):
        return None


def _when(q: dict) -> str:
    t = _parse_time(q.get("as_of")) or _parse_time(q.get("fetched_at"))
    if not t:
        return "time unknown"
    return t.astimezone(PT).strftime("%Y-%m-%d %H:%M:%S PT (America/Los_Angeles)")


def _safe_detail(q: dict) -> str:
    d = (q.get("detail") or "").strip()
    if "://" in d:  # never echo a URL (may carry a key)
        return ""
    return d


def _detail_suffix(q: dict, live: bool) -> str:
    d = _safe_detail(q)
    if not d:
        return ""
    # Don't repeat the obvious "public ticker" line unless it clarifies a fallback.
    if live and "no USDC-USD product" in d:
        return f"\n  note: {d}"
    if live and "test token" in d:
        return f"\n  note: {d}"
    return ""


def _format_health(health: list) -> str:
    if not health:
        return "Health: n/a"
    bits = []
    for h in health:
        if not isinstance(h, dict):
            continue
        src = h.get("source") or "?"
        st = h.get("status") or "?"
        bits.append(f"{src} {st}")
    return "Health: " + " · ".join(bits)


def handle_price(client: PriceClient, args: list[str], include_balances: bool = False,
                 snapshot_path: str | None = None, now=None) -> str:
    try:
        symbol, slug = parse_args(args)
    except ValueError as e:
        return str(e)
    report = client.fetch(symbol=symbol, slug=slug)
    balances = None
    if include_balances:
        snap = cb_snap.load_snapshot(snapshot_path)
        balances = cb_snap.format_balances(
            snap, now=now, quotes=report.get("quotes") or [], path=str(snapshot_path or ""),
        )
    return format_report(report, balances=balances)
