#!/usr/bin/env python3
"""STANDALONE EXPERIMENT — not used by JANA, IMPER, or JANUS.

Kyleigh asked what happens if we "take the zeros out" of 18 decimals by keeping only 6
(dropping the last 12 decimal digits). This script shows that this is truncation, not
display formatting: any non-zero amount in the dropped places is lost, and several
real amounts round to zero.

The real path keeps exact 18-decimal integer base units (wei). Display may strip
trailing zeros ("1.100000000000000000" -> "1.1") without changing the value.
Signing a trimmed amount versus the untrimmed amount is a different number: JANUS
would treat them as different payments (underpay, or a symmetry failure).

Run:  python3 scripts/trim18_to_6_experiment.py
"""
from __future__ import annotations

from decimal import Decimal

DEC18 = 18
TRIM = 12  # 18 - 6
SCALE = 10**TRIM  # 10**12


def to_wei(eth: Decimal | int) -> int:
    if isinstance(eth, int):
        return eth
    return int((eth * (10**DEC18)).to_integral_value())


def wei_to_eth(wei: int) -> str:
    d = Decimal(wei).scaleb(-DEC18)
    s = format(d, "f")
    if "." in s:
        s = s.rstrip("0").rstrip(".")
    return s if s else "0"


SAMPLES = [
    ("1 wei", 1),
    ("999999999999 wei", 999_999_999_999),
    ("0.0000001 ETH", Decimal("0.0000001")),
    ("0.123456789012345678 ETH", Decimal("0.123456789012345678")),
    ("1 ETH", Decimal("1")),
    ("1000 ETH", Decimal("1000")),
]


def trim_to_6(wei: int) -> tuple[int, int, int]:
    """Drop the last 12 decimal digits. Returns (trimmed_wei, lost_wei, trimmed_as_6dec_units)."""
    units_6 = wei // SCALE  # integer 6-dec units (as if the amount were a 6-dec token)
    trimmed_wei = units_6 * SCALE  # that 6-dec figure written back as 18-dec wei (zeros appended)
    lost = wei - trimmed_wei
    return trimmed_wei, lost, units_6


def main() -> None:
    print("Trim 18 decimals to 6 by dropping the last 12 digits (INTEGER DIVISION, not rounding).")
    print("This script is an experiment only. Nexus does not trim; it keeps exact wei.")
    print()
    rows = []
    hdr = ("sample", "original wei", "original ETH", "trimmed wei", "trimmed ETH", "lost wei", "lost %", "rounds to zero", "6-dec units kept")
    rows.append(hdr)
    for name, raw in SAMPLES:
        wei = to_wei(raw)
        trimmed, lost, units_6 = trim_to_6(wei)
        pct = (Decimal(lost) * 100 / Decimal(wei)) if wei else Decimal(0)
        # exact percent string, no float
        pct_s = format(pct, "f")
        if "." in pct_s:
            pct_s = pct_s.rstrip("0").rstrip(".")
        zero = "yes" if trimmed == 0 and wei != 0 else "no"
        rows.append((name, str(wei), wei_to_eth(wei), str(trimmed), wei_to_eth(trimmed), str(lost), pct_s + "%", zero, str(units_6)))

    # pretty table
    widths = [max(len(r[i]) for r in rows) for i in range(len(hdr))]
    def line(r):
        return " | ".join(r[i].ljust(widths[i]) for i in range(len(hdr)))
    print(line(rows[0]))
    print("-+-".join("-" * w for w in widths))
    for r in rows[1:]:
        print(line(r))

    print()
    print("If a payer signs the trimmed amount vs the untrimmed amount:")
    print("  They are different integers. Example: 1 ETH is 1000000000000000000 wei;")
    print("  trimmed-to-6 is still 1000000000000000000 (trailing zeros only). But")
    print("  0.123456789012345678 ETH trims to 0.123456 ETH — 789012345678 wei short.")
    print("  JANUS signs and checks the exact proposal amount. A trimmed proposal for")
    print("  an untrimmed decree under-pays (the smaller amount can still pass symmetry")
    print("  if it is <= max_price). A payer-signed transfer of a different amount than")
    print("  the verified proposal would not match the reserved spend; the vault never")
    print("  re-signs. If IMPER lies about the amount, symmetry fails: S ↑ ◇ ↓↔ × ❽ ⚠☠")
    print("  (amount over the decree's max, or a split lie). The real path never trims.")


if __name__ == "__main__":
    main()
