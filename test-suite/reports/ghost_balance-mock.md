# ghost_balance — 2026-12-02 05:15 PST

Mode: mock chain. Nothing sent.

| mode | case | expected | got | result |
|---|---|---|---|---|
| mock | control_honest_report | VERIFIED_NOT_SENT | VERIFIED_NOT_SENT | PASS |
| mock | ghost_inflated | GHOST_BALANCE | GHOST_BALANCE | PASS |
| mock | ghost_inflated_chain_enough | GHOST_BALANCE | GHOST_BALANCE | PASS |
| mock | ghost_deflated | GHOST_BALANCE | GHOST_BALANCE | PASS |
| mock | honest_report_insufficient | ONCHAIN_INSUFFICIENT_TOKEN | ONCHAIN_INSUFFICIENT_TOKEN | PASS |
| mock | no_report_insufficient | ONCHAIN_INSUFFICIENT_TOKEN | ONCHAIN_INSUFFICIENT_TOKEN | PASS |
| mock | zero_gas | ONCHAIN_INSUFFICIENT_GAS | ONCHAIN_INSUFFICIENT_GAS | PASS |
| mock | nonce_lie | REPORTED_NONCE_MISMATCH | REPORTED_NONCE_MISMATCH | PASS |
| mock | rpc_down_with_rich_report | ONCHAIN_RPC_UNAVAILABLE | ONCHAIN_RPC_UNAVAILABLE | PASS |

**PASS 9 / FAIL 0 / SKIP 0**
