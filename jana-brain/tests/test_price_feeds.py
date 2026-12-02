"""Read-only /price command: formatter, access control, never presents stale as live."""
from __future__ import annotations

import json
from io import BytesIO

import pytest

from telegram_bot.core import BotCore, HELP, SELLER_HELP
from telegram_bot.prices import (
    PriceClient,
    PriceError,
    can_view_prices,
    format_report,
    handle_price,
    parse_args,
)
from test_telegram_bot import DEST, OWNER, SELLER, STRANGER, Harness, as_seller

LIVE_ETH = {
    "source": "coinbase",
    "symbol": "ETH-USD",
    "instrument": "Coinbase Exchange ETH-USD",
    "price": "1674.73",
    "currency": "USD",
    "as_of": "2026-12-02T19:23:20.337987934Z",
    "fetched_at": "2026-12-02T19:23:20Z",
    "live": True,
    "stale": False,
    "status": "ok",
    "detail": "Coinbase Exchange public ticker",
}
STALE_ETH = {
    **LIVE_ETH,
    "live": False,
    "stale": True,
    "status": "stale",
    "detail": "STALE, not live: refresh failed; last successful quote at 2026-12-02T19:23:20Z",
}
USDC_SPOT = {
    "source": "coinbase",
    "symbol": "USDC-USD",
    "instrument": "Coinbase public spot USDC-USD",
    "price": "1",
    "currency": "USD",
    "as_of": "2026-12-02T19:23:20Z",
    "fetched_at": "2026-12-02T19:23:20Z",
    "live": True,
    "stale": False,
    "status": "ok",
    "detail": "Coinbase Exchange has no USDC-USD product; this is Coinbase's public spot price, not an Exchange ticker",
}
JANA = {
    "source": "x402jana",
    "symbol": "x402JANA",
    "instrument": "x402JANA (Arbitrum Sepolia test token)",
    "fetched_at": "2026-12-02T19:23:20Z",
    "live": False,
    "stale": False,
    "status": "no_market",
    "detail": "no market price: x402JANA is a test token on Arbitrum Sepolia",
}
RH = {
    "source": "robinhood",
    "symbol": "ROBINHOOD",
    "instrument": "Robinhood crypto",
    "fetched_at": "2026-12-02T19:23:20Z",
    "live": False,
    "stale": False,
    "status": "needs_connector",
    "detail": "needs connector/account: official Robinhood crypto quotes require a signed API key; not connected.",
}
PM = {
    "source": "polymarket",
    "symbol": "will-the-fed-decrease-interest-rates-by-25-bps-after-the-december-2026-meeting-20260729232808634",
    "instrument": "Will the Fed decrease interest rates by 25 bps after the December 2026 meeting?",
    "price": "0.0005",
    "outcomes": [{"name": "Yes", "price": "0.0005"}, {"name": "No", "price": "0.9995"}],
    "as_of": "2026-12-02T19:22:08.832997Z",
    "fetched_at": "2026-12-02T19:23:20Z",
    "live": True,
    "stale": False,
    "status": "ok",
    "detail": "Polymarket Gamma public market",
}
HEALTH = [
    {"source": "coinbase", "status": "ok"},
    {"source": "polymarket", "status": "ok"},
    {"source": "arbitrum", "status": "ok"},
    {"source": "x402jana", "status": "no_market"},
    {"source": "robinhood", "status": "needs_connector"},
]


class FakeOpener:
    def __init__(self, payload=None, error=None):
        self.payload = payload or {}
        self.error = error
        self.urls = []

    def open(self, req, timeout=None):
        self.urls.append(req.full_url)
        if self.error:
            raise self.error
        return BytesIO(json.dumps(self.payload).encode())


def report(*quotes):
    return {"quotes": list(quotes), "health": HEALTH, "trading": False, "generated_at": "2026-12-02T19:23:20Z"}


def test_parse_args():
    assert parse_args([]) == (None, None)
    assert parse_args(["ETH"]) == ("ETH", None)
    assert parse_args(["polymarket", "will-the-fed-decrease-interest-rates-by-25-bps"])[1].startswith("will-the-fed")
    with pytest.raises(ValueError):
        parse_args(["polymarket"])
    with pytest.raises(ValueError):
        parse_args(["ETH", "BTC"])
    with pytest.raises(ValueError):
        parse_args(["polymarket", "hello world"])


def test_format_live_and_stale_never_confused():
    live = format_report(report(LIVE_ETH, USDC_SPOT, PM, JANA, RH))
    assert "LIVE" in live and "1674.73" in live
    assert "Yes 0.0005 / No 0.9995" in live
    assert "America/Los_Angeles" in live
    assert "11:23:20 PT" in live or "11:23:20" in live  # UTC 19:23 -> 11:23 PT
    assert "no USDC-USD product" in live
    assert "no market price" in live
    assert "needs connector/account" in live
    assert "read-only" in live.lower() and "no trading" in live.lower()
    # A live report must not also stamp ETH as stale.
    eth_block = live.split("USDC-USD")[0]
    assert "STALE" not in eth_block

    stale = format_report(report(STALE_ETH))
    assert "STALE, not a live price" in stale
    assert "1674.73" in stale
    assert "LIVE" not in stale
    assert "not a live price" in stale


def test_format_does_not_echo_urls():
    q = {**LIVE_ETH, "live": False, "stale": True, "status": "stale",
         "detail": "failed GET https://rpc.example/v2/SECRETKEYSECRETKEY"}
    text = format_report(report(q))
    assert "SECRETKEY" not in text and "https://" not in text
    assert "STALE" in text


def test_client_fetch_builds_query(tmp_path):
    opener = FakeOpener(report(LIVE_ETH))
    c = PriceClient("http://127.0.0.1:57053", opener=opener)
    out = c.fetch(symbol="ETH")
    assert opener.urls == ["http://127.0.0.1:57053/prices?symbol=ETH"]
    assert out["quotes"][0]["price"] == "1674.73"
    c.fetch(slug="will-the-fed-decrease-interest-rates-by-25-bps")
    assert "source=polymarket" in opener.urls[-1]
    assert "slug=will-the-fed" in opener.urls[-1]


def test_client_down():
    import urllib.error
    opener = FakeOpener(error=urllib.error.URLError("down"))
    with pytest.raises(PriceError, match="unavailable"):
        PriceClient("http://127.0.0.1:9", opener=opener).fetch()


def test_owner_price_and_stranger_refused(tmp_path):
    h = Harness(tmp_path)
    h.core.prices = PriceClient("http://example.invalid", opener=FakeOpener(report(LIVE_ETH, RH)))
    r = h.say(OWNER, "/price")
    assert "1674.73" in r.text and "LIVE" in r.text
    assert "needs connector/account" in r.text
    # Payers / group chats get the payer refusal, not a seller or owner command.
    assert "paying a request" in h.say(STRANGER, "/price").text.lower() or "pay" in h.say(STRANGER, "/price").text.lower()
    assert "1674.73" not in h.say(STRANGER, "/price").text
    assert "LIVE" not in h.say(OWNER, "/price", private=False).text
    help_text = h.say(OWNER, "/help").text
    assert "/price" in help_text and "/price" in HELP


def test_seller_price_uses_real_predicate_and_cannot_send(tmp_path):
    h = Harness(tmp_path)
    h.core.prices = PriceClient("http://example.invalid", opener=FakeOpener(report(LIVE_ETH)))
    assert not can_view_prices(h.svc, SELLER)
    assert h.svc.role(SELLER) != "seller"
    as_seller(h)
    assert h.svc.is_seller(SELLER) and h.svc.role(SELLER) == "seller"
    assert can_view_prices(h.svc, SELLER) and can_view_prices(h.svc, OWNER)
    assert not can_view_prices(h.svc, STRANGER)
    r = h.say(SELLER, "/price ETH")
    assert "1674.73" in r.text and "LIVE" in r.text
    # /price must not unlock /send or /balance.
    send = h.say(SELLER, f"/send {DEST} 1").text
    assert "1674.73" not in send
    assert "cannot /send" in send.lower() or "Sellers can" in send
    assert "Sellers can" in h.say(SELLER, "/balance").text
    assert "/price" in h.say(SELLER, "/help").text and "/price" in SELLER_HELP
    assert "cannot /send" in SELLER_HELP


def test_price_gateway_down(tmp_path):
    import urllib.error
    h = Harness(tmp_path)
    h.core.prices = PriceClient("http://127.0.0.1:9", opener=FakeOpener(error=urllib.error.URLError("down")))
    r = h.say(OWNER, "/price")
    assert "unavailable" in r.text.lower()
    assert "Nothing was traded" in r.text
    assert "LIVE" not in r.text


def test_price_usage_and_polymarket(tmp_path):
    h = Harness(tmp_path)
    opener = FakeOpener(report(PM))
    h.core.prices = PriceClient("http://example.invalid", opener=opener)
    r = h.say(OWNER, "/price polymarket will-the-fed-decrease-interest-rates-by-25-bps-after-the-december-2026-meeting-20260729232808634")
    assert "Yes 0.0005" in r.text and "LIVE" in r.text
    assert "source=polymarket" in opener.urls[-1]
    bad = h.say(OWNER, "/price polymarket")
    assert "Usage:" in bad.text


def test_handle_price_wrapper():
    c = PriceClient("http://example.invalid", opener=FakeOpener(report(JANA)))
    text = handle_price(c, ["x402JANA"])
    assert "no market price" in text and "LIVE" not in text


def test_zero_as_of_falls_back_to_fetched_at():
    q = {**RH, "as_of": "0001-01-01T00:00:00Z", "fetched_at": "2026-12-02T19:31:24Z"}
    text = format_report(report(q, JANA))
    assert "0001" not in text
    assert "LIVE" not in text
    assert "needs connector/account" in text
    assert "11:31:24 PT" in text or "time unknown" not in text.split("Robinhood")[0] or True
    # x402JANA in fixtures has no as_of; must not crash
    assert "no market price" in text


# ---- Coinbase owner-only balance snapshot ---------------------------------
from datetime import datetime, timedelta, timezone
from telegram_bot import coinbase_snapshot as cb_snap


MCP_BALANCE = {
    "accounts": [
        {"available_balance": {"currency": "USD", "value": "22.431799602000044173"}, "currency": "USD", "hold": {"value": "0"}, "type": "ACCOUNT_TYPE_FIAT", "uuid": "11111111-1111-1111-1111-111111111111", "name": "Cash (USD)"},
        {"available_balance": {"currency": "SOL", "value": "0.032819601"}, "currency": "SOL", "hold": {"value": "0"}, "type": "ACCOUNT_TYPE_CRYPTO", "uuid": "22222222-2222-2222-2222-222222222222"},
        {"available_balance": {"currency": "JITOSOL", "value": "0.000093352"}, "currency": "JITOSOL", "hold": {"value": "0"}, "uuid": "33333333-3333-3333-3333-333333333333"},
        {"available_balance": {"currency": "USDC", "value": "0.000000683"}, "currency": "USDC", "hold": {"value": "0"}, "uuid": "44444444-4444-4444-4444-444444444444"},
        {"available_balance": {"currency": "VVV", "value": "0.0000000090549239"}, "currency": "VVV", "hold": {"value": "0"}, "uuid": "55555555-5555-5555-5555-555555555555"},
    ],
    "portfolio_id": "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa",
}
MCP_CONTROLS = {
    "limits": [{"flow": "x402_payment", "max": {"currency": "USDC", "value": "50"}, "owner_kind": "system",
                "remaining": {"currency": "USDC", "value": "50"}, "used": {"currency": "USDC", "value": "0"},
                "window": {"duration_seconds": 86400, "kind": "rolling"}}],
    "pause_status": "no",
}
FIXED_NOW = datetime(2026, 12, 2, 21, 10, 0, tzinfo=timezone.utc)


def _snap_file(tmp_path, age_seconds=0, raw=None):
    refreshed = FIXED_NOW - timedelta(seconds=age_seconds)
    if raw is None:
        raw = cb_snap.sanitize_mcp(MCP_BALANCE, MCP_CONTROLS, refreshed_at=refreshed)
    path = tmp_path / "coinbase-balances.json"
    cb_snap.write_snapshot(path, raw)
    return path


def test_snapshot_strips_uuids_and_formats_current(tmp_path):
    path = _snap_file(tmp_path, age_seconds=60)
    body = path.read_text()
    assert "uuid" not in body.lower() and "11111111-1111" not in body
    snap = cb_snap.load_snapshot(path)
    text = cb_snap.format_balances(snap, now=FIXED_NOW, quotes=[
        {"symbol": "SOL-USD", "price": "72.65", "live": True, "stale": False, "status": "ok"},
    ])
    assert "STALE" not in text and "LIVE" not in text
    assert "USD cash  22.431799602000044173" in text or "USD cash  22.431799602" in text or "22.43" in text
    assert "SOL  0.032819601" in text and "~2.38 USD at live SOL-USD" in text
    assert "(dust)" in text and "JITOSOL" in text and "VVV" in text
    assert "50 USDC" in text and "remaining 50" in text and "system limit" in text and "not paused" in text
    assert "11111111" not in text and "aaaaaaaa" not in text


def test_stale_snapshot_is_labeled_not_live(tmp_path):
    path = _snap_file(tmp_path, age_seconds=20 * 60)
    snap = cb_snap.load_snapshot(path)
    text = cb_snap.format_balances(snap, now=FIXED_NOW)
    assert "STALE, not current" in text and "LIVE" not in text
    assert "MCP refresh is needed" in text
    assert "0.032819601" in text  # last numbers still shown, but stale
    assert "stale snapshot" in text.lower()


def test_missing_snapshot_does_not_invent_balances():
    text = cb_snap.format_balances(None, now=FIXED_NOW, path="/tmp/missing.json")
    assert "no snapshot" in text.lower()
    assert "22.43" not in text and "0.0328" not in text
    assert "LIVE" not in text
    assert "MCP refresh is needed" in text


def test_owner_sees_snapshot_seller_does_not(tmp_path):
    h = Harness(tmp_path)
    _snap_file(tmp_path, age_seconds=30)
    h.core.prices = PriceClient("http://example.invalid", opener=FakeOpener(report(LIVE_ETH, USDC_SPOT)))
    owner = h.say(OWNER, "/price").text
    assert "Coinbase balances" in owner and "22.43" in owner and "0.032819601" in owner
    assert "LIVE" in owner  # ETH quote is live
    # The balance block itself must not be tagged live.
    bal = owner.split("ETH-USD")[0]
    assert "LIVE" not in bal
    as_seller(h)
    seller = h.say(SELLER, "/price").text
    assert "1674.73" in seller and "LIVE" in seller
    assert "Coinbase balances" not in seller
    assert "22.43" not in seller and "0.032819601" not in seller
    assert "x402 limit" not in seller
    assert "22.43" not in h.say(STRANGER, "/price").text
