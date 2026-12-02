"""Read-only Coinbase *balance* snapshot for the owner /price view.

The bot process cannot call Coinbase MCP. A snapshot file is written by a
separate, read-only MCP refresh (see scripts/write_coinbase_snapshot.py).
No secrets or account UUIDs are stored or shown. Stale snapshots are labeled
stale and are never presented as live. Missing or invalid files produce no
invented balances.
"""
from __future__ import annotations

import json
import os
import re
import stat
from datetime import datetime, timedelta, timezone
from decimal import Decimal, InvalidOperation
from pathlib import Path
from typing import Any
from zoneinfo import ZoneInfo

PT = ZoneInfo("America/Los_Angeles")
SCHEMA = "jana.coinbase_snapshot.v1"
DEFAULT_TTL = timedelta(minutes=15)
DEFAULT_NAME = "coinbase-balances.json"
CURRENCY_RE = re.compile(r"^[A-Z][A-Z0-9]{1,15}$")
# Keys that must never land in the snapshot or in chat.
FORBIDDEN_KEY = re.compile(
    r"(uuid|account_id|portfolio_id|user_id|email|password|token|secret|key|address|url)$",
    re.I,
)
UUID_RE = re.compile(
    r"\b[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}\b"
)


def default_ttl() -> timedelta:
    raw = os.environ.get("JANA_BOT_COINBASE_SNAPSHOT_TTL", "").strip()
    if raw:
        try:
            # seconds, or a trailing unit: 15m / 15s / 1h
            if raw.endswith(("s", "m", "h")) and raw[:-1].isdigit():
                n = int(raw[:-1])
                return {"s": timedelta(seconds=n), "m": timedelta(minutes=n), "h": timedelta(hours=n)}[raw[-1]]
            return timedelta(seconds=int(raw))
        except (ValueError, KeyError):
            pass
    return DEFAULT_TTL


def snapshot_path(state_dir: str | os.PathLike | None) -> Path:
    env = os.environ.get("JANA_BOT_COINBASE_SNAPSHOT", "").strip()
    if env:
        return Path(env)
    return Path(state_dir or ".") / DEFAULT_NAME


def _dec(s: Any) -> Decimal | None:
    if s is None:
        return None
    try:
        d = Decimal(str(s).strip())
    except (InvalidOperation, ValueError, ArithmeticError):
        return None
    if not d.is_finite():
        return None
    return d


def _trim_amount(d: Decimal) -> str:
    s = format(d, "f")
    if "." in s:
        s = s.rstrip("0").rstrip(".")
    return s or "0"


def _strip_forbidden(obj: Any) -> Any:
    if isinstance(obj, dict):
        return {k: _strip_forbidden(v) for k, v in obj.items() if not FORBIDDEN_KEY.search(str(k))}
    if isinstance(obj, list):
        return [_strip_forbidden(v) for v in obj]
    if isinstance(obj, str) and UUID_RE.search(obj):
        return "[redacted]"
    return obj


def _parse_time(raw: Any) -> datetime | None:
    if not raw or str(raw).startswith("0001-01-01"):
        return None
    try:
        t = datetime.fromisoformat(str(raw).replace("Z", "+00:00"))
        if t.tzinfo is None:
            t = t.replace(tzinfo=timezone.utc)
        if t.year < 2000:
            return None
        return t.astimezone(timezone.utc)
    except (TypeError, ValueError, OverflowError, OSError):
        return None


def _pt(t: datetime) -> str:
    return t.astimezone(PT).strftime("%Y-%m-%d %H:%M:%S PT (America/Los_Angeles)")


def sanitize_mcp(balance: dict | None, controls: dict | None, *, refreshed_at: datetime | None = None) -> dict:
    """Build a safe snapshot from coinbase_balance + coinbase_agent_controls_get payloads."""
    now = (refreshed_at or datetime.now(timezone.utc)).astimezone(timezone.utc)
    accounts: list[dict] = []
    raw_accounts = (balance or {}).get("accounts") if isinstance(balance, dict) else None
    if isinstance(raw_accounts, list):
        for acc in raw_accounts:
            if not isinstance(acc, dict):
                continue
            cur = str(acc.get("currency") or "").upper()
            if not CURRENCY_RE.match(cur):
                continue
            avail = _dec((acc.get("available_balance") or {}).get("value") if isinstance(acc.get("available_balance"), dict) else acc.get("available"))
            hold = _dec((acc.get("hold") or {}).get("value") if isinstance(acc.get("hold"), dict) else acc.get("hold")) or Decimal(0)
            if avail is None:
                continue
            typ = str(acc.get("type") or acc.get("kind") or "")
            kind = "cash" if cur == "USD" or typ.endswith("FIAT") else "crypto"
            accounts.append({
                "currency": cur,
                "available": _trim_amount(avail),
                "hold": _trim_amount(hold),
                "kind": kind,
            })
    agent: dict[str, Any] = {}
    if isinstance(controls, dict):
        agent["pause_status"] = str(controls.get("pause_status") or "unknown")
        limits = controls.get("limits") if isinstance(controls.get("limits"), list) else []
        for lim in limits:
            if not isinstance(lim, dict) or lim.get("flow") != "x402_payment":
                continue
            def amt(key):
                v = lim.get(key)
                if isinstance(v, dict):
                    return _trim_amount(_dec(v.get("value")) or Decimal(0)), v.get("currency") or "USDC"
                d = _dec(v)
                return (_trim_amount(d) if d is not None else None), "USDC"
            mx, c1 = amt("max")
            used, c2 = amt("used")
            rem, c3 = amt("remaining")
            window = lim.get("window") if isinstance(lim.get("window"), dict) else {}
            dur = window.get("duration_seconds")
            agent["x402_daily_limit"] = mx
            agent["x402_daily_used"] = used
            agent["x402_daily_remaining"] = rem
            agent["currency"] = c1 or c2 or c3 or "USDC"
            if dur:
                agent["window"] = f"rolling {int(dur) // 3600}h" if int(dur) % 3600 == 0 else f"rolling {dur}s"
            else:
                agent["window"] = "rolling 24h"
            if lim.get("owner_kind"):
                agent["owner_kind"] = str(lim["owner_kind"])
    snap = {
        "schema": SCHEMA,
        "source": "coinbase_mcp",
        "refreshed_at": now.strftime("%Y-%m-%dT%H:%M:%SZ"),
        "portfolio_label": "Default",
        "accounts": accounts,
        "agent": agent,
        "note": "read-only snapshot from Coinbase MCP; the bot does not log in, trade, or move funds",
    }
    return _strip_forbidden(snap)


def write_snapshot(path: Path, snapshot: dict, *, mode: int = 0o600) -> Path:
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    body = json.dumps(_strip_forbidden(snapshot), indent=2, sort_keys=True) + "\n"
    if UUID_RE.search(body):
        raise ValueError("refusing to write a snapshot that still contains a UUID")
    tmp = path.with_suffix(path.suffix + ".tmp")
    tmp.write_text(body, encoding="utf-8")
    os.chmod(tmp, mode)
    tmp.replace(path)
    os.chmod(path, mode)
    return path


def load_snapshot(path: Path | str | None) -> dict | None:
    """Return a sanitized snapshot dict, or None if missing/invalid. Never invents balances."""
    if not path:
        return None
    p = Path(path)
    try:
        raw = p.read_text(encoding="utf-8-sig")
    except OSError:
        return None
    try:
        data = json.loads(raw)
    except json.JSONDecodeError:
        return None
    if not isinstance(data, dict):
        return None
    data = _strip_forbidden(data)
    accounts = data.get("accounts")
    if not isinstance(accounts, list):
        return None
    clean = []
    for acc in accounts:
        if not isinstance(acc, dict):
            continue
        cur = str(acc.get("currency") or "").upper()
        avail = _dec(acc.get("available"))
        if not CURRENCY_RE.match(cur) or avail is None:
            continue
        hold = _dec(acc.get("hold")) or Decimal(0)
        clean.append({
            "currency": cur,
            "available": _trim_amount(avail),
            "hold": _trim_amount(hold),
            "kind": acc.get("kind") or ("cash" if cur == "USD" else "crypto"),
        })
    data["accounts"] = clean
    data["refreshed_at_dt"] = _parse_time(data.get("refreshed_at") or data.get("as_of"))
    return data


def classify_freshness(snapshot: dict, *, now: datetime | None = None, ttl: timedelta | None = None) -> str:
    """'current', 'stale', or 'missing'."""
    t = snapshot.get("refreshed_at_dt")
    if t is None:
        return "missing"
    now = now or datetime.now(timezone.utc)
    if now.tzinfo is None:
        now = now.replace(tzinfo=timezone.utc)
    ttl = ttl or default_ttl()
    return "current" if (now - t) <= ttl else "stale"


def _live_px(quotes: list[dict] | None, currency: str) -> Decimal | None:
    if not quotes:
        return None
    want = f"{currency}-USD"
    for q in quotes:
        if not isinstance(q, dict):
            continue
        if q.get("symbol") != want:
            continue
        if not q.get("live") or q.get("stale") or q.get("status") != "ok":
            return None
        return _dec(q.get("price"))
    if currency == "USD":
        return Decimal(1)
    return None


def format_balances(
    snapshot: dict | None,
    *,
    now: datetime | None = None,
    quotes: list[dict] | None = None,
    path: str | None = None,
) -> str:
    """Owner-only block. Never says LIVE. Stale is explicit. No UUIDs."""
    if snapshot is None:
        where = path or "the snapshot file"
        return (
            "Coinbase balances: no snapshot on this box.\n"
            "  A read-only Coinbase MCP refresh is needed (the bot cannot call Coinbase itself).\n"
            "  See docs/PRICE_FEEDS.md (Coinbase balance snapshot).\n"
            f"  expected file: {where}"
        )
    freshness = classify_freshness(snapshot, now=now)
    refreshed = snapshot.get("refreshed_at_dt")
    when = _pt(refreshed) if refreshed else "time unknown"
    if freshness == "current":
        head = (
            "Coinbase balances (read-only snapshot, not a live ticker)\n"
            f"  current as of {when}"
        )
    else:
        head = (
            "Coinbase balances (STALE, not current — not live)\n"
            f"  last refresh {when}\n"
            "  A new read-only Coinbase MCP refresh is needed (the bot cannot call Coinbase itself)."
        )
    lines = [head]
    accounts = snapshot.get("accounts") or []
    if not accounts:
        lines.append("  (snapshot has no holdings)")
    for acc in accounts:
        cur = acc["currency"]
        amt = acc["available"]
        d = _dec(amt)
        tag = ""
        px = _live_px(quotes, cur)
        usd = None
        if d is not None and px is not None:
            usd = d * px
            if usd < Decimal("0.01"):
                tag = "  (dust)"
        elif d is not None and cur != "USD" and d < Decimal("0.001"):
            tag = "  (dust)"
        label = "USD cash" if cur == "USD" else cur
        extra = ""
        if usd is not None and cur != "USD" and tag != "  (dust)":
            extra = f"  (~{_trim_amount(usd.quantize(Decimal('0.01')))} USD at live {cur}-USD)"
        elif usd is not None and tag == "  (dust)":
            extra = ""
        hold = _dec(acc.get("hold") or 0)
        hold_s = f", {_trim_amount(hold)} on hold" if hold and hold > 0 else ""
        lines.append(f"  {label}  {amt}{hold_s}{tag}{extra}")
    agent = snapshot.get("agent") or {}
    if agent:
        lim = agent.get("x402_daily_limit")
        used = agent.get("x402_daily_used")
        rem = agent.get("x402_daily_remaining")
        cur = agent.get("currency") or "USDC"
        window = agent.get("window") or "rolling 24h"
        kind = agent.get("owner_kind") or ""
        pause = agent.get("pause_status") or "unknown"
        pause_s = "not paused" if pause == "no" else f"pause_status={pause}"
        if lim is not None:
            who = " (system limit)" if kind == "system" else ""
            lines.append(
                f"  Agent x402 limit: {lim} {cur} / {window}{who}"
                + (f"  ·  used {used}" if used is not None else "")
                + (f"  ·  remaining {rem}" if rem is not None else "")
                + f"  ·  {pause_s}"
            )
            if freshness != "current":
                lines.append("  (limit figures are from the stale snapshot, not a live meter)")
    note = (snapshot.get("note") or "").strip()
    if note and "://" not in note and not UUID_RE.search(note):
        lines.append(f"  {note}")
    text = "\n".join(lines)
    if UUID_RE.search(text):
        text = UUID_RE.sub("[redacted]", text)
    return text
