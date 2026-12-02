"""Bot configuration: process env first, then an allowlisted subset of one env file.

Secrets rules (docs/TELEGRAM_BOT.md):
  * The bot token and the RPC URL are read only to be used; they are never printed, logged or echoed.
    A `Redactor` scrubs them (and anything shaped like a Telegram token) from replies and log records.
  * The env file (default /home/box/secrets/sovereign-nexus.env) is parsed for an ALLOWLIST of keys.
    `JANUS_SIGNER_PRIVATE_KEY` is deliberately not on it: the bot never holds a signing key (only JANUS does).
"""
from __future__ import annotations

import logging
import os
import re
import stat
from dataclasses import dataclass, field
from decimal import Decimal, InvalidOperation
from pathlib import Path
from typing import Mapping

DEFAULT_ENV_FILE = "/home/box/secrets/sovereign-nexus.env"
BOT_ENV_FILE = "/home/box/secrets/jana-telegram.env"   # TELEGRAM_BOT_TOKEN lives here (mode 600)
# Later files override earlier ones; process env overrides all of them.
DEFAULT_ENV_FILES = (DEFAULT_ENV_FILE, BOT_ENV_FILE)
# The ONLY keys ever taken from the env file. Never add a private key here.
ENV_FILE_KEYS = frozenset({
    "TELEGRAM_BOT_TOKEN", "JANA_OWNER_TELEGRAM_ID", "ARB_SEPOLIA_RPC_URL", "JANA_PAYER_ADDRESS",
    "JANUS_SETTLEMENT_ENABLED", "VENICE_API_KEY", "JANA_FEE_ADDRESS", "JANA_FEE_BPS",
})
FORBIDDEN_KEYS = frozenset({"JANUS_SIGNER_PRIVATE_KEY"})

ARBITRUM_SEPOLIA_CHAIN_ID = 421614
X402JANA_ADDRESS = "0x4d9b4ea6b9b2e629617dd3309fa90aac6368c6bc"
X402JANA_SYMBOL = "x402JANA"
X402JANA_DECIMALS = 6

_TG_TOKEN = re.compile(r"(?<!\d)\d{6,}:[A-Za-z0-9_-]{30,}")
_ADDR = re.compile(r"^0x[0-9a-fA-F]{40}$")


class ConfigError(ValueError):
    pass


def parse_env_file(path: str | os.PathLike) -> dict[str, str]:
    """Allowlisted KEY=VALUE pairs from `path`. Missing file -> {}. Never raises on content, never logs it."""
    out: dict[str, str] = {}
    try:
        text = Path(path).read_text(encoding="utf-8-sig")  # utf-8-sig: tolerate the BOM Windows Notepad adds
    except OSError:
        return out
    for line in text.splitlines():
        line = line.strip()
        if not line or line.startswith("#") or "=" not in line:
            continue
        k, v = line.split("=", 1)
        k = k.strip().removeprefix("export ").strip()
        v = v.strip().strip("'\"")
        if k in ENV_FILE_KEYS and v:
            out[k] = v
    return out


def env_file_mode_ok(path: str | os.PathLike) -> bool:
    try:
        return (Path(path).stat().st_mode & (stat.S_IRWXG | stat.S_IRWXO)) == 0
    except OSError:
        return True


class Redactor:
    """Scrubs known secret values and Telegram-token-shaped strings out of any text."""

    def __init__(self, secrets: list[str] | None = None):
        self._secrets: list[str] = []
        for s in secrets or []:
            self.add(s)

    def add(self, s: str | None) -> None:
        if s and len(s) >= 6 and s not in self._secrets:
            self._secrets.append(s)
            self._secrets.sort(key=len, reverse=True)

    def __call__(self, text: str) -> str:
        for s in self._secrets:
            text = text.replace(s, "[redacted]")
        return _TG_TOKEN.sub("[redacted]", text)


class RedactingFilter(logging.Filter):
    def __init__(self, redact: Redactor):
        super().__init__()
        self.redact = redact

    def filter(self, record: logging.LogRecord) -> bool:
        try:
            record.msg = self.redact(record.getMessage())
            record.args = None
            if record.exc_info:  # exception text can carry a URL with the token in it
                import traceback
                record.msg += "\n" + self.redact("".join(traceback.format_exception(*record.exc_info)))
                record.exc_info = None
        except Exception:  # never let logging break the bot
            record.msg, record.args = "[log record dropped by redactor]", None
        return True


def _dec(env: Mapping[str, str], key: str, default: str) -> Decimal:
    raw = env.get(key, "") or default
    try:
        d = Decimal(raw)
    except InvalidOperation:
        raise ConfigError(f"{key} is not a number") from None
    if d <= 0:
        raise ConfigError(f"{key} must be > 0")
    return d


@dataclass(frozen=True)
class BotConfig:
    token: str = field(default="", repr=False)
    owner_id: int | None = None
    rpc_url: str = field(default="", repr=False)
    venice_key: str = field(default="", repr=False)
    venice_model: str = ""
    payer_address: str = ""             # PUBLIC address of the JANA hot wallet (JANUS's signer). Never a key.
    imper_addr: str = "127.0.0.1:57051"
    janus_addr: str = "127.0.0.1:57052"
    janus_bin: str = ""
    janus_config: str = ""
    janus_db: str = ""
    payee_host: str = "127.0.0.1"
    payee_port: int = 58410
    state_dir: str = ""
    max_per_tx: Decimal = Decimal("100")
    max_daily: Decimal = Decimal("1000")
    confirmations: int = 3
    pending_ttl_secs: int = 120
    settlement_env: str = ""            # the bot's view of JANUS_SETTLEMENT_ENABLED ("", "true", "false")
    app_url: str = ""                   # https URL of the STATIC Mini App page (no backend); see docs
    fee_address: str = ""               # PUBLIC address that receives the 5% platform fee on seller requests
    fee_bps: int = 500                  # 5% = 500 / 10000

    @property
    def settlement_hint(self) -> str:
        return self.settlement_env.strip().lower()

    def redactor(self) -> Redactor:
        return Redactor([self.token, self.rpc_url, self.venice_key])


def _app_url(merged: Mapping[str, str], state_dir: str) -> str:
    """JANA_BOT_APP_URL, else the first line of <state_dir>/app_url.txt (written by the tunnel script). Must be https."""
    url = merged.get("JANA_BOT_APP_URL", "").strip()
    if not url:
        try:
            url = (Path(state_dir) / "app_url.txt").read_text(encoding="utf-8-sig").strip().splitlines()[0].strip()
        except (OSError, IndexError):
            url = ""
    return url if url.startswith("https://") else ""


def app_url_provider(cfg: "BotConfig"):
    """Callable returning the current Mini App URL: the configured one, else app_url.txt re-read each call."""
    return lambda: cfg.app_url or _app_url({}, cfg.state_dir)


def load_config(environ: Mapping[str, str] | None = None, env_file: str | None = None) -> BotConfig:
    environ = os.environ if environ is None else environ
    if env_file is not None:
        paths: tuple[str, ...] = (env_file,)
    elif environ.get("JANA_BOT_ENV_FILE"):
        paths = tuple(p for p in environ["JANA_BOT_ENV_FILE"].split(os.pathsep) if p)
    else:
        paths = DEFAULT_ENV_FILES
    merged: dict[str, str] = {}
    for path in paths:
        merged.update(parse_env_file(path))
    # Process env wins over the file (only allowlisted + JANA_BOT_* / JANUS_* / HERMES names are read).
    for k, v in environ.items():
        if k in FORBIDDEN_KEYS:
            continue
        if k in ENV_FILE_KEYS or k.startswith(("JANA_BOT_", "JANA_PAYER", "JANA_FEE", "JANUS_ADDR", "IMPER_ADDR", "JANUS_CONFIG", "JANUS_DB_PATH")):
            if v != "":
                merged[k] = v
    owner = merged.get("JANA_OWNER_TELEGRAM_ID", "").strip()
    if owner and not re.fullmatch(r"\d{1,20}", owner):
        raise ConfigError("JANA_OWNER_TELEGRAM_ID must be a numeric Telegram user id")
    payer = merged.get("JANA_PAYER_ADDRESS", "").strip()
    if payer and not _ADDR.match(payer):
        raise ConfigError("JANA_PAYER_ADDRESS must be a 0x address (public address only, never a key)")
    per_tx = _dec(merged, "JANA_BOT_MAX_PER_TX", "100")
    daily = _dec(merged, "JANA_BOT_MAX_DAILY", "1000")
    if per_tx > daily:
        raise ConfigError("JANA_BOT_MAX_PER_TX must be <= JANA_BOT_MAX_DAILY")
    fee_addr = merged.get("JANA_FEE_ADDRESS", "").strip() or payer
    if fee_addr and not _ADDR.match(fee_addr):
        raise ConfigError("JANA_FEE_ADDRESS must be a 0x address (public address only, never a key)")
    fee_bps_raw = merged.get("JANA_FEE_BPS", "500") or "500"
    try:
        fee_bps = int(fee_bps_raw)
    except ValueError:
        raise ConfigError("JANA_FEE_BPS must be an integer in 0..9999") from None
    if fee_bps < 0 or fee_bps >= 10000:
        raise ConfigError("JANA_FEE_BPS must be in 0..9999 (500 = 5%)")
    state_dir = merged.get("JANA_BOT_STATE_DIR", "") or str(Path.home() / "jana-telegram-data")
    return BotConfig(
        token=merged.get("TELEGRAM_BOT_TOKEN", "").strip(),
        owner_id=int(owner) if owner else None,
        rpc_url=merged.get("ARB_SEPOLIA_RPC_URL", "").strip(),
        venice_key=merged.get("VENICE_API_KEY", "").strip(),
        venice_model=merged.get("JANA_BOT_VENICE_MODEL", "").strip(),
        payer_address=payer,
        imper_addr=merged.get("IMPER_ADDR", "127.0.0.1:57051"),
        janus_addr=merged.get("JANUS_ADDR", "127.0.0.1:57052"),
        janus_bin=merged.get("JANA_BOT_JANUS_BIN", ""),
        janus_config=merged.get("JANUS_CONFIG", merged.get("JANA_BOT_JANUS_CONFIG", "")),
        janus_db=merged.get("JANUS_DB_PATH", "") or str(Path(state_dir) / "janus-ledger.sqlite"),
        payee_host="127.0.0.1",
        payee_port=int(merged.get("JANA_BOT_PAYEE_PORT", "58410")),
        state_dir=state_dir,
        max_per_tx=per_tx,
        max_daily=daily,
        confirmations=int(merged.get("JANA_BOT_CONFIRMATIONS", "3")),
        pending_ttl_secs=int(merged.get("JANA_BOT_CONFIRM_TTL_SECS", "120")),
        settlement_env=merged.get("JANUS_SETTLEMENT_ENABLED", ""),
        app_url=_app_url(merged, state_dir),
        fee_address=fee_addr.lower() if fee_addr else "",
        fee_bps=fee_bps,
    )
