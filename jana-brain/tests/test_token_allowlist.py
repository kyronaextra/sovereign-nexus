"""JANA token allowlist: USDC and x402JANA by default on Sepolia; typed refusal for anything else."""
import json
from decimal import Decimal

import pytest

import main
import token_allowlist as ta
import w4roman_compiler as w4

CIRCLE = "0x75faf114eafb1BDbe2F0316DF893fd58CE46AA4d"
X402 = "0x4D9b4ea6B9B2E629617dd3309FA90aaC6368c6Bc"  # x402JANA TEST token, Arbitrum Sepolia
PAYER = "0x00000000000000000000000000000000000000aa"
SEPOLIA = 421614


def _c():
    return main.Classification(intent_class="purchase_data", asset="traffic_data", max_price_usdc=Decimal("0.10"), priority="high")


def _entry(addr, sym, chain=SEPOLIA, dec=6):
    return {"chain_id": chain, "address": addr, "symbol": sym, "decimals": dec}


@pytest.fixture(autouse=True)
def _clean_env(monkeypatch):
    for k in ("JANA_TOKENS_FILE", "JANA_TOKEN_SYMBOL", "USDC_CONTRACT_ADDRESS", "JANA_PAYER_ADDRESS"):
        monkeypatch.delenv(k, raising=False)


@pytest.fixture
def with_x402(tmp_path, monkeypatch):
    f = tmp_path / "tokens.json"
    f.write_text(json.dumps([_entry(CIRCLE, "USDC"), _entry(X402, "x402JANA")]))
    monkeypatch.setenv("JANA_TOKENS_FILE", str(f))
    return f


def test_default_allowlist_is_circle_usdc_and_x402jana():
    toks = ta.load()
    assert {t.symbol for t in toks if t.chain_id == SEPOLIA} == {"USDC", "x402JANA"}
    assert ta.find_by_address(toks, SEPOLIA, CIRCLE) is not None
    assert ta.find_by_address(toks, SEPOLIA, X402) is not None
    assert ta.find_by_address(toks, 1, CIRCLE) is None  # bound to its chain id
    assert ta.find_by_address(toks, 42161, X402) is None  # no mainnet x402JANA


def test_unlisted_lookalike_is_still_rejected():
    with pytest.raises(w4.TokenNotAllowlisted):
        w4.compile_decree(_c(), token_address="0x9999999999999999999999999999999999999999", payer_address=PAYER)


def test_usdc_compiles_by_default():
    d = w4.compile_decree(_c(), token_address=CIRCLE, payer_address=PAYER)
    assert d.token_address == bytes.fromhex(CIRCLE[2:])


def test_x402jana_compiles_by_default():
    d = w4.compile_decree(_c(), token_address=X402, payer_address=PAYER)
    assert d.token_address == bytes.fromhex(X402[2:]) and d.chain_id == SEPOLIA
    d2 = w4.compile_decree(_c(), token_symbol="x402JANA", payer_address=PAYER)
    assert d2.token_address == d.token_address


def test_typed_error_is_a_value_error_so_existing_handlers_catch_it():
    assert issubclass(w4.TokenNotAllowlisted, ValueError)


def test_x402jana_compiles_when_added_by_config(with_x402):
    d = w4.compile_decree(_c(), token_address=X402, payer_address=PAYER)
    assert d.token_address == bytes.fromhex(X402[2:]) and d.chain_id == SEPOLIA
    # by symbol, case-insensitive
    d2 = w4.compile_decree(_c(), token_symbol="X402JANA", payer_address=PAYER)
    assert d2.token_address == d.token_address


def test_env_symbol_selects_the_token(with_x402, monkeypatch):
    monkeypatch.setenv("JANA_TOKEN_SYMBOL", "x402JANA")
    d = w4.compile_decree(_c(), payer_address=PAYER)
    assert d.token_address == bytes.fromhex(X402[2:])


def test_config_does_not_loosen_unknown_tokens(with_x402):
    with pytest.raises(w4.TokenNotAllowlisted):
        w4.compile_decree(_c(), token_address="0x9999999999999999999999999999999999999999", payer_address=PAYER)
    with pytest.raises(w4.TokenNotAllowlisted):
        w4.compile_decree(_c(), token_address=X402, payer_address=PAYER, chain_id=42161)


def test_token_must_still_be_chosen_explicitly():
    with pytest.raises(ValueError):
        w4.compile_decree(_c(), payer_address=PAYER)


def test_legacy_env_address_must_be_allowlisted(monkeypatch):
    monkeypatch.setenv("USDC_CONTRACT_ADDRESS", "0x9999999999999999999999999999999999999999")
    with pytest.raises(w4.TokenNotAllowlisted):
        w4.compile_decree(_c(), payer_address=PAYER)
    monkeypatch.setenv("USDC_CONTRACT_ADDRESS", CIRCLE)
    assert w4.compile_decree(_c(), payer_address=PAYER).token_address == bytes.fromhex(CIRCLE[2:])


@pytest.mark.parametrize(
    "entries",
    [
        [],
        [_entry(CIRCLE, "USDC"), _entry("0x1234", "BAD")],
        [_entry(CIRCLE, "USDC"), _entry("0x" + "0" * 40, "ZERO")],
        [_entry(CIRCLE, "USDC"), _entry(X402, "x402JANA", dec=18)],
        [_entry(CIRCLE, "USDC"), _entry(X402, "x402JANA", chain=1)],
        [_entry(CIRCLE, "USDC"), _entry(X402, "USDC")],  # look-alike called USDC
        [_entry(CIRCLE, "USDC"), _entry(X402, "usdc")],
        [_entry(CIRCLE, "CASH")],  # Circle under another name
        [_entry(CIRCLE, "USDC"), _entry(X402, "A"), _entry(X402, "B")],
        [_entry(CIRCLE, "USDC"), _entry(X402, "A"), _entry("0x" + "5" * 40, "a")],
        [_entry(CIRCLE, "USDC"), _entry(X402, "x402 JANA")],
        [_entry(CIRCLE, "USDC"), {"chain_id": SEPOLIA, "address": X402, "symbol": "x", "decimals": 6, "extra": 1}],
    ],
)
def test_bad_allowlist_config_fails_closed(tmp_path, monkeypatch, entries):
    f = tmp_path / "t.json"
    f.write_text(json.dumps(entries))
    monkeypatch.setenv("JANA_TOKENS_FILE", str(f))
    with pytest.raises(ta.AllowlistConfigError):
        ta.load()
    # and nothing compiles
    with pytest.raises(ta.AllowlistConfigError):
        w4.compile_decree(_c(), token_address=CIRCLE, payer_address=PAYER)


def test_file_replaces_default_so_usdc_must_be_listed_again(tmp_path, monkeypatch):
    f = tmp_path / "t.json"
    f.write_text(json.dumps([_entry(X402, "x402JANA")]))
    monkeypatch.setenv("JANA_TOKENS_FILE", str(f))
    with pytest.raises(w4.TokenNotAllowlisted):
        w4.compile_decree(_c(), token_address=CIRCLE, payer_address=PAYER)


def test_missing_or_garbled_file_fails_closed(tmp_path, monkeypatch):
    monkeypatch.setenv("JANA_TOKENS_FILE", str(tmp_path / "nope.json"))
    with pytest.raises(ta.AllowlistConfigError):
        ta.load()
    bad = tmp_path / "bad.json"
    bad.write_text("{not json")
    monkeypatch.setenv("JANA_TOKENS_FILE", str(bad))
    with pytest.raises(ta.AllowlistConfigError):
        ta.load()


def test_cli_reports_typed_error_and_sends_nothing(monkeypatch, capsys):
    monkeypatch.setenv("JANA_PAYER_ADDRESS", PAYER)
    monkeypatch.setenv("USDC_CONTRACT_ADDRESS", "0x9999999999999999999999999999999999999999")
    rc = main.main(["buy traffic data under 0.10 USDC", "--dry-run"])
    out = json.loads(capsys.readouterr().out)
    assert rc == 2 and out["error_type"] == "TokenNotAllowlisted"
