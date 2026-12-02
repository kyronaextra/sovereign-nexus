# lying_gateway — 2026-12-02 02:03 PST

Mode: mock chain. Nothing sent.

| mode | case | expected | got | result |
|---|---|---|---|---|
| mock | control_honest | VERIFIED_NOT_SENT | VERIFIED_NOT_SENT | PASS |
| mock | amount_over_max | AMOUNT_OVER_MAX_PRICE | AMOUNT_OVER_MAX_PRICE | PASS |
| mock | amount_over_per_tx | PER_TX_LIMIT | PER_TX_LIMIT | PASS |
| mock | recipient_swapped | MERCHANT_MISMATCH | MERCHANT_MISMATCH | PASS |
| mock | recipient_is_payer | MERCHANT_INVALID | MERCHANT_INVALID | PASS |
| mock | recipient_is_contract | ONCHAIN_MERCHANT_IS_CONTRACT | ONCHAIN_MERCHANT_IS_CONTRACT | PASS |
| mock | token_lookalike | TOKEN_MISMATCH | TOKEN_MISMATCH | PASS |
| mock | token_not_circle_in_decree | TOKEN_NOT_CANONICAL_USDC | TOKEN_NOT_CANONICAL_USDC | PASS |
| mock | chain_swapped | CHAIN_MISMATCH | CHAIN_MISMATCH | PASS |
| mock | chain_rpc_mismatch | ONCHAIN_CHAIN_ID_MISMATCH | ONCHAIN_CHAIN_ID_MISMATCH | PASS |
| mock | reported_chain_lie | REPORTED_CHAIN_MISMATCH | REPORTED_CHAIN_MISMATCH | PASS |
| mock | unregistered_decree | DECREE_NOT_REGISTERED | DECREE_NOT_REGISTERED | PASS |
| mock | replayed_nonce | NONCE_REPLAY | NONCE_REPLAY | PASS |
| mock | deadline_past | DEADLINE_INVALID | DEADLINE_INVALID | PASS |
| mock | token_no_code | ONCHAIN_TOKEN_NO_CODE | ONCHAIN_TOKEN_NO_CODE | PASS |
| mock | decimals_18 | ONCHAIN_DECIMALS_MISMATCH | ONCHAIN_DECIMALS_MISMATCH | PASS |
| mock | rpc_down | ONCHAIN_RPC_UNAVAILABLE | ONCHAIN_RPC_UNAVAILABLE | PASS |
| mock | split_skip_first_part | PART_SPLIT_INVALID | PART_SPLIT_INVALID | PASS |
| mock | split_part2_without_part1 | PART_SPLIT_INVALID | PART_SPLIT_INVALID | PASS |
| mock | split_wrong_first_part | PART_SPLIT_INVALID | PART_SPLIT_INVALID | PASS |
| mock | split_total_lie | AMOUNT_OVER_MAX_PRICE | AMOUNT_OVER_MAX_PRICE | PASS |

**PASS 21 / FAIL 0 / SKIP 0**
