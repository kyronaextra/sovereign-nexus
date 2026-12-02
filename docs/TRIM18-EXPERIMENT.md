# Experiment: trimming 18 decimals to 6 (not the real path)

Kyleigh asked what happens if we take 18-decimal amounts and “take the zeros out” by keeping
only 6 decimals (dropping the last 12 digits). This is a **standalone experiment**. JANA, IMPER
and JANUS do **not** trim: they keep exact integer wei. Display may strip trailing zeros
(`1.100000000000000000` → `1.1`) without changing the value.

Method: `trimmed_wei = (wei // 10^12) * 10^12` (integer division, not rounding).

| sample | original wei | original ETH | trimmed wei | trimmed ETH | lost wei | lost % | rounds to zero | 6-dec units kept |
|---|---|---|---|---|---|---|---|---|
| 1 wei | 1 | 0.000000000000000001 | 0 | 0 | 1 | 100% | yes | 0 |
| 999999999999 wei | 999999999999 | 0.000000999999999999 | 0 | 0 | 999999999999 | 100% | yes | 0 |
| 0.0000001 ETH | 100000000000 | 0.0000001 | 0 | 0 | 100000000000 | 100% | yes | 0 |
| 0.123456789012345678 ETH | 123456789012345678 | 0.123456789012345678 | 123456000000000000 | 0.123456 | 789012345678 | 0.00063910000575108% | no | 123456 |
| 1 ETH | 1000000000000000000 | 1 | 1000000000000000000 | 1 | 0 | 0% | no | 1000000 |
| 1000 ETH | 1000000000000000000000 | 1000 | 1000000000000000000000 | 1000 | 0 | 0% | no | 1000000000 |

## What this shows

- **1 wei**, **999,999,999,999 wei** (just under 10⁻⁶ ETH), and **0.0000001 ETH** all become **zero**.
  Anything smaller than 0.000001 ETH disappears.
- **0.123456789012345678 ETH** becomes **0.123456 ETH**. 789,012,345,678 wei are thrown away
  (about 0.000639% of the payment).
- **1 ETH** and **1000 ETH** are unchanged: they have only trailing zeros in the last 12 places.
  That is the case “if there are zeros we’ll take them out” — and the *display* path already does
  that without dropping any value. Truncating first is only safe when those 12 digits are already zero.

## If a payer signs the trimmed amount vs the untrimmed amount

They are different integers. JANUS checks and (if settlement is on) signs the **exact** proposal
`amount_units`. Consequences:

- A trimmed proposal against an untrimmed decree **under-pays** (e.g. 0.123456 instead of
  0.123456789012345678). If the trimmed amount is still ≤ `max_price`, **symmetry can still pass**
  and JANUS would sign the smaller transfer. The missing wei never move.
- A payer-signed ERC-20 `transfer` of a different amount than the reserved proposal would not
  match the ledger; JANUS never re-signs.
- If IMPER *lies* about the amount (over the decree’s max, or a split lie), symmetry fails with
  the Lying Gateway trace `S ↑ ◇ ↓↔ × ❽ ⚠☠`.

1000 ETH in wei is 10²¹, which does not fit the `uint64` wire field (max ≈ 18.45 ETH). The real
path keeps exact 18-decimal math *inside* that width and the per-token cap (default 1 WETH per tx,
5 WETH per day); it does not trim to fit.

Re-run: `python3 scripts/trim18_to_6_experiment.py`.
