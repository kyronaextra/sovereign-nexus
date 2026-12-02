"""Non-custodial 95/5 platform fee for seller payment requests.

A seller request asks the payer to make TWO on-chain transfers of x402JANA on Arbitrum Sepolia:
  * seller_units  -> the seller's own wallet  (they set it with /setwallet)
  * fee_units     -> the owner's fee address  (JANA_FEE_ADDRESS, default the owner payee)

The bot never holds, pools, or withdraws seller funds. There is no custodial balance.

Split math (exact integers in 6-decimal base units, never floats, never trimmed):

    seller_units = amount_units * (10000 - fee_bps) // 10000
    fee_units    = amount_units - seller_units

The remainder of the division, if any, goes to the **fee** side (Kyleigh's 5%, default
fee_bps=500). Amounts that would leave either leg at 0 are refused (the smallest payable
request at 500 bps is 2 base units = 0.000002 x402JANA, which splits 1 + 1).

Owner-created requests are not split: 100% goes to the owner payee, fee_units = 0.
"""
from __future__ import annotations

BPS_DENOM = 10_000
DEFAULT_FEE_BPS = 500  # 5%


class SplitError(ValueError):
    """The amount cannot be split with both legs at least 1 unit."""


def min_split_units(fee_bps: int = DEFAULT_FEE_BPS) -> int:
    """Smallest amount_units that yields both legs >= 1 at this bps (remainder on the fee side)."""
    if fee_bps <= 0:
        return 1
    if fee_bps >= BPS_DENOM:
        raise SplitError("fee_bps must be in 0..9999")
    for n in range(1, BPS_DENOM + 2):
        seller = n * (BPS_DENOM - fee_bps) // BPS_DENOM
        if seller >= 1 and n - seller >= 1:
            return n
    return BPS_DENOM


def split_units(amount_units: int, fee_bps: int = DEFAULT_FEE_BPS) -> tuple[int, int]:
    """Return (seller_units, fee_units). Exact integer math; remainder on the fee side."""
    if not isinstance(amount_units, int) or isinstance(amount_units, bool) or amount_units <= 0:
        raise SplitError("amount must be a positive integer of base units")
    if not isinstance(fee_bps, int) or isinstance(fee_bps, bool) or fee_bps < 0 or fee_bps >= BPS_DENOM:
        raise SplitError("fee_bps must be in 0..9999")
    if fee_bps == 0:
        return amount_units, 0
    seller = amount_units * (BPS_DENOM - fee_bps) // BPS_DENOM
    fee = amount_units - seller
    if seller <= 0 or fee <= 0:
        raise SplitError(
            f"amount is too small to split at {fee_bps} bps with both legs at least 1 unit "
            f"(need at least {min_split_units(fee_bps)} base units)"
        )
    return seller, fee
