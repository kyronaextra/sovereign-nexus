"""EIP-55 checksums for seller wallets (Arbitrum Sepolia / testnet use).

All-lowercase and all-uppercase inputs are accepted and returned in EIP-55 form.
Mixed-case input must already be a correct checksum or it is refused (no silent fix).
"""
from __future__ import annotations

import re

from Crypto.Hash import keccak

_HEX40 = re.compile(r"^0x[0-9a-fA-F]{40}$")
# EIP-55 example (the address itself, from the spec).
EIP55_EXAMPLE = "0x5aAeb6053F3E94C9b9A09f33669435E7Ef1BeAed"


class ChecksumError(ValueError):
    pass


def _keccak256_ascii(text: str) -> str:
    return keccak.new(digest_bits=256, data=text.encode("ascii")).hexdigest()


def to_checksum(addr: str) -> str:
    if not isinstance(addr, str):
        raise ChecksumError("That is not a valid 0x address (40 hex characters).")
    raw = addr.strip()
    if raw.startswith("0X"):
        raw = "0x" + raw[2:]
    if not _HEX40.match(raw):
        raise ChecksumError("That is not a valid 0x address (40 hex characters).")
    h = raw.lower()[2:]
    hashed = _keccak256_ascii(h)
    out = "".join(c.upper() if int(hashed[i], 16) >= 8 else c for i, c in enumerate(h))
    return "0x" + out


def validate_checksum_address(addr: str) -> str:
    """Return the EIP-55 address, or raise ChecksumError. Never 'fixes' a wrong mixed-case checksum."""
    if not isinstance(addr, str):
        raise ChecksumError("That is not a valid 0x address (40 hex characters).")
    a = addr.strip()
    if a.startswith("0X"):
        a = "0x" + a[2:]
    if not _HEX40.match(a):
        raise ChecksumError("That is not a valid 0x address (40 hex characters).")
    body = a[2:]
    mixed = body != body.lower() and body != body.upper()
    checked = to_checksum(a)
    if mixed and a != checked:
        raise ChecksumError("That address fails the EIP-55 checksum. Check the capital letters and try again.")
    return checked
