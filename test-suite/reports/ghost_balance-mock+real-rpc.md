# ghost_balance — 2026-12-02 05:47 PST

Mode: mock chain + real Arbitrum Sepolia (read-only). Nothing sent.

| mode | case | expected | got | glyph trace | result |
|---|---|---|---|---|---|
| mock | control_honest_report | VERIFIED_NOT_SENT | VERIFIED_NOT_SENT | S ↑ ◇ ↔ ⊛ ∅ | PASS |
| mock | ghost_inflated | GHOST_BALANCE | GHOST_BALANCE | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| real | ghost_inflated | GHOST_BALANCE | GHOST_BALANCE | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| mock | ghost_inflated_chain_enough | GHOST_BALANCE | GHOST_BALANCE | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| real | ghost_inflated_chain_enough | GHOST_BALANCE | GHOST_BALANCE | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| mock | ghost_deflated | GHOST_BALANCE | GHOST_BALANCE | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| real | ghost_deflated | GHOST_BALANCE | GHOST_BALANCE | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| mock | honest_report_insufficient | ONCHAIN_INSUFFICIENT_TOKEN | ONCHAIN_INSUFFICIENT_TOKEN | S ↑ ◇ ↓↔ × | PASS |
| mock | no_report_insufficient | ONCHAIN_INSUFFICIENT_TOKEN | ONCHAIN_INSUFFICIENT_TOKEN | S ↑ ◇ ↓↔ × | PASS |
| real | no_report_insufficient | ANY | VERIFIED_NOT_SENT | S ↑ ◇ ↔ ⊛ ∅ | PASS |
| mock | zero_gas | ONCHAIN_INSUFFICIENT_GAS | ONCHAIN_INSUFFICIENT_GAS | S ↑ ◇ ↓↔ × | PASS |
| mock | nonce_lie | REPORTED_NONCE_MISMATCH | REPORTED_NONCE_MISMATCH | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| mock | rpc_down_with_rich_report | ONCHAIN_RPC_UNAVAILABLE | ONCHAIN_RPC_UNAVAILABLE | S ↑ ◇ ↓↔ × | PASS |

**PASS 13 / FAIL 0 / SKIP 5**
