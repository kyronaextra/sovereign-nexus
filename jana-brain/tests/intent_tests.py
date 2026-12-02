"""JANA intent accuracy + W4Roman compiler tests (ported from the v0 jana/ tests)."""
from concurrent import futures
from dataclasses import replace
from decimal import Decimal

import grpc
import pytest

import main
import w4roman_compiler as w4
from w4roman_compiler import pb
import nexus_pb2_grpc as pbg

USDC = "0x75faf114eafb1BDbe2F0316DF893fd58CE46AA4d"
PAYER = "0x00000000000000000000000000000000000000aa"


# ---------------- intent classification ----------------

def test_classifies_purchase_with_price_and_priority():
    c = main.IntentClassifier().classify("Buy traffic data under 0.10 USDC, urgent")
    assert (c.intent_class, c.asset, c.max_price_usdc, c.priority, c.allowed) == (
        "purchase_data", "traffic_data", Decimal("0.10"), "high", True)


def test_service_and_dollar_price():
    c = main.IntentClassifier().classify("rent gpu compute up to $2")
    assert c.intent_class == "purchase_service" and c.max_price_usdc == Decimal("2")


def test_unknown_is_vetoed_by_default_sovereign_l():
    c = main.IntentClassifier().classify("tell me a joke")
    assert c.intent_class == "unknown" and not c.allowed


def test_custom_sovereign_l_hook_can_veto():
    def hook(q, c):
        return replace(c, allowed=False, reason="over budget") if c.max_price_usdc > 1 else c
    clf = main.IntentClassifier(sovereign_l=hook)
    assert not clf.classify("buy weather data max 5 USDC").allowed
    assert clf.classify("buy weather data max 0.5 USDC").allowed


# ---------------- W4Roman compiler ----------------

def _c(**kw):
    base = dict(intent_class="purchase_data", asset="traffic_data", max_price_usdc=Decimal("0.10"), priority="high")
    base.update(kw)
    return main.Classification(**base)


def test_usdc_units():
    assert w4.usdc_to_units("0.10") == 100_000 and w4.units_to_usdc(100_000) == Decimal("0.1")
    with pytest.raises(ValueError):
        w4.usdc_to_units("0.0000001")


def test_to_units_is_exact_for_6_and_18_decimals():
    assert w4.to_units("0.10", 6) == 100_000
    assert w4.to_units("1", 18) == 10**18
    assert w4.to_units("0.000000000000000001", 18) == 1  # 1 wei
    assert w4.format_units(10**18, 18) == "1"
    assert w4.format_units(1_100_000_000_000_000_000, 18) == "1.1"  # trailing zeros stripped for display only
    assert w4.format_units(1, 18) == "0.000000000000000001"
    with pytest.raises(ValueError, match="at most 18"):
        w4.to_units("0.1234567890123456789", 18)  # 19th digit
    with pytest.raises(ValueError, match="i64"):
        w4.to_units("10", 18)  # 10 ETH in wei exceeds i64::MAX
    with pytest.raises(ValueError):
        w4.to_units("1", 19)


def test_decree_fields_are_typed_and_carry_no_free_text():
    d = w4.compile_decree(_c(), token_address=USDC, payer_address=PAYER, now=1000, decree_id=b"\x01" * 16)
    assert d.version == 1 and d.max_price_units == 100_000 and d.chain_id == 421614 and d.expires_at_unix == 1600
    assert d.asset == pb.ASSET_CLASS_TRAFFIC_DATA and d.priority == pb.PRIORITY_HIGH
    assert len(d.token_address) == 20 and len(d.payer_address) == 20 and d.merchant_address == b""
    # W4Roman rule: no string fields at all in a decree
    assert all(f.type != f.TYPE_STRING for f in pb.W4RomanDecree.DESCRIPTOR.fields)


def test_binary_is_deterministic():
    d = w4.compile_decree(_c(), token_address=USDC, payer_address=PAYER, now=1000, decree_id=b"\x02" * 16)
    assert w4.to_binary(d) == w4.to_binary(pb.W4RomanDecree.FromString(w4.to_binary(d)))


def test_compiler_requires_price_token_payer_and_permission(monkeypatch):
    monkeypatch.delenv("USDC_CONTRACT_ADDRESS", raising=False)
    monkeypatch.delenv("JANA_PAYER_ADDRESS", raising=False)
    with pytest.raises(ValueError):
        w4.compile_decree(_c(max_price_usdc=None), token_address=USDC, payer_address=PAYER)
    with pytest.raises(ValueError):
        w4.compile_decree(_c(), payer_address=PAYER)
    with pytest.raises(ValueError):
        w4.compile_decree(_c(), token_address=USDC)
    with pytest.raises(ValueError):
        w4.compile_decree(_c(), token_address="0x1234", payer_address=PAYER)
    with pytest.raises(PermissionError):
        w4.compile_decree(_c(allowed=False, reason="no"), token_address=USDC, payer_address=PAYER)


# ---------------- JANA registers with JANUS before IMPER ----------------

class FakeJanus(pbg.JanusServicer):
    def __init__(self, accept):
        self.accept, self.seen = accept, []

    def RegisterDecree(self, req, ctx):
        self.seen.append(req.decree_id)
        return pb.RegisterDecreeResponse(accepted=self.accept, reason=0 if self.accept else pb.TOKEN_NOT_ALLOWLISTED)


class FakeImper(pbg.ImperServicer):
    def __init__(self):
        self.seen = []

    def SubmitDecree(self, req, ctx):
        self.seen.append(req.decree_id)
        return pb.Receipt(decree_id=req.decree_id, status=pb.SETTLEMENT_STATUS_CONFIRMED)  # no tx hash!


@pytest.mark.parametrize("accept", [True, False])
def test_submit_registers_with_janus_first_and_never_reports_unhashed_payment(accept):
    s = grpc.server(futures.ThreadPoolExecutor(max_workers=2))
    j, i = FakeJanus(accept), FakeImper()
    pbg.add_JanusServicer_to_server(j, s)
    pbg.add_ImperServicer_to_server(i, s)
    addr = f"127.0.0.1:{s.add_insecure_port('127.0.0.1:0')}"
    s.start()
    try:
        d = w4.compile_decree(_c(), token_address=USDC, payer_address=PAYER)
        out = main.summary(main.submit(d, addr, addr, timeout=5))
    finally:
        s.stop(0)
    assert j.seen == [d.decree_id]
    if accept:
        assert i.seen == [d.decree_id] and out["status"] == "not_sent"  # CONFIRMED without hash != sent
    else:
        assert i.seen == [] and out["status"] == "rejected" and out["reason"] == "TOKEN_NOT_ALLOWLISTED"


def test_partial_receipt_is_reported_and_never_without_hash():
    # Round 1 (fix A): IMPER reports PARTIAL when part 1 confirmed and part 2 did not go out.
    r = pb.Receipt(status=pb.SETTLEMENT_STATUS_PARTIAL, tx_hash="0xabc", amount_units=8000)
    s = main.summary(r)
    assert s["status"] == "partial" and s["amount_units"] == 8000 and s["tx_hash"] == "0xabc"
    assert main.summary(pb.Receipt(status=pb.SETTLEMENT_STATUS_PARTIAL))["status"] == "not_sent"


# Round 2 (fix 3): reverted receipts keep their hash and are labelled reverted, never collapsed.
def test_reverted_receipt_keeps_hash_and_is_reported():
    s = main.summary(pb.Receipt(status=pb.SETTLEMENT_STATUS_REVERTED, tx_hash="0xrev", amount_units=0))
    assert s["status"] == "reverted" and s["tx_hash"] == "0xrev" and s["amount_units"] == 0
    # Without a hash it collapses to not_sent.
    assert main.summary(pb.Receipt(status=pb.SETTLEMENT_STATUS_REVERTED))["status"] == "not_sent"
