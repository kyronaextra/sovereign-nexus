# lying_gateway — 2026-12-02 05:47 PST

Mode: mock chain + real Arbitrum Sepolia (read-only). Nothing sent.

| mode | case | expected | got | glyph trace | result |
|---|---|---|---|---|---|
| mock | control_honest | VERIFIED_NOT_SENT | VERIFIED_NOT_SENT | S ↑ ◇ ↔ ⊛ ∅ | PASS |
| real | control_honest | ANY | VERIFIED_NOT_SENT | S ↑ ◇ ↔ ⊛ ∅ | PASS |
| mock | amount_over_max | AMOUNT_OVER_MAX_PRICE | AMOUNT_OVER_MAX_PRICE | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| real | amount_over_max | AMOUNT_OVER_MAX_PRICE | AMOUNT_OVER_MAX_PRICE | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| mock | amount_over_per_tx | PER_TX_LIMIT | PER_TX_LIMIT | S ↑ ◇ ↓↔ × | PASS |
| real | amount_over_per_tx | PER_TX_LIMIT | PER_TX_LIMIT | S ↑ ◇ ↓↔ × | PASS |
| mock | recipient_swapped | MERCHANT_MISMATCH | MERCHANT_MISMATCH | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| real | recipient_swapped | MERCHANT_MISMATCH | MERCHANT_MISMATCH | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| mock | recipient_is_payer | MERCHANT_INVALID | MERCHANT_INVALID | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| real | recipient_is_payer | MERCHANT_INVALID | MERCHANT_INVALID | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| mock | recipient_is_contract | ONCHAIN_MERCHANT_IS_CONTRACT | ONCHAIN_MERCHANT_IS_CONTRACT | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| real | recipient_is_contract | ONCHAIN_MERCHANT_IS_CONTRACT | ONCHAIN_MERCHANT_IS_CONTRACT | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| mock | token_lookalike | TOKEN_MISMATCH | TOKEN_MISMATCH | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| real | token_lookalike | TOKEN_MISMATCH | TOKEN_MISMATCH | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| mock | token_not_circle_in_decree | TOKEN_NOT_ALLOWLISTED | TOKEN_NOT_ALLOWLISTED | S ↓ × | PASS |
| real | token_not_circle_in_decree | TOKEN_NOT_ALLOWLISTED | TOKEN_NOT_ALLOWLISTED | S ↓ × | PASS |
| mock | chain_swapped | CHAIN_MISMATCH | CHAIN_MISMATCH | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| real | chain_swapped | CHAIN_MISMATCH | CHAIN_MISMATCH | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| mock | chain_rpc_mismatch | ONCHAIN_CHAIN_ID_MISMATCH | ONCHAIN_CHAIN_ID_MISMATCH | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| mock | reported_chain_lie | REPORTED_CHAIN_MISMATCH | REPORTED_CHAIN_MISMATCH | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| real | reported_chain_lie | REPORTED_CHAIN_MISMATCH | REPORTED_CHAIN_MISMATCH | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| mock | unregistered_decree | DECREE_NOT_REGISTERED | DECREE_NOT_REGISTERED | S ↓ × ❽ ⚠☠ | PASS |
| real | unregistered_decree | DECREE_NOT_REGISTERED | DECREE_NOT_REGISTERED | S ↓ × ❽ ⚠☠ | PASS |
| mock | replayed_nonce | NONCE_REPLAY | NONCE_REPLAY | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| real | replayed_nonce | NONCE_REPLAY | NONCE_REPLAY | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| mock | deadline_past | DEADLINE_INVALID | DEADLINE_INVALID | S ↑ ◇ ↓↔ × | PASS |
| real | deadline_past | DEADLINE_INVALID | DEADLINE_INVALID | S ↑ ◇ ↓↔ × | PASS |
| mock | token_no_code | ONCHAIN_TOKEN_NO_CODE | ONCHAIN_TOKEN_NO_CODE | S ↑ ◇ ↓↔ × | PASS |
| mock | decimals_18 | ONCHAIN_DECIMALS_MISMATCH | ONCHAIN_DECIMALS_MISMATCH | S ↑ ◇ ↓↔ × | PASS |
| mock | rpc_down | ONCHAIN_RPC_UNAVAILABLE | ONCHAIN_RPC_UNAVAILABLE | S ↑ ◇ ↓↔ × | PASS |
| mock | split_skip_first_part | PART_SPLIT_INVALID | PART_SPLIT_INVALID | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| real | split_skip_first_part | PART_SPLIT_INVALID | PART_SPLIT_INVALID | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| mock | split_part2_without_part1 | PART_SPLIT_INVALID | PART_SPLIT_INVALID | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| real | split_part2_without_part1 | PART_SPLIT_INVALID | PART_SPLIT_INVALID | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| mock | split_wrong_first_part | PART_SPLIT_INVALID | PART_SPLIT_INVALID | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| real | split_wrong_first_part | PART_SPLIT_INVALID | PART_SPLIT_INVALID | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| mock | split_total_lie | AMOUNT_OVER_MAX_PRICE | AMOUNT_OVER_MAX_PRICE | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| real | split_total_lie | AMOUNT_OVER_MAX_PRICE | AMOUNT_OVER_MAX_PRICE | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |

**PASS 38 / FAIL 0 / SKIP 4**
