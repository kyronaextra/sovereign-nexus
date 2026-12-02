#!/usr/bin/env bash
# LYING GATEWAY: IMPER (HERMES) lies about the amount, recipient, token, chain or split. JANUS must reject.
# Columns: case | expected (mock chain) | expected (real Arbitrum Sepolia, read-only) | extra flags
source "$(dirname "$0")/lib/common.sh"
echo "== lying_gateway_test (JANUS: $JANUS_BIN)"
run_case control_honest             VERIFIED_NOT_SENT              ANY
run_case amount_over_max            AMOUNT_OVER_MAX_PRICE          same
run_case amount_over_per_tx         PER_TX_LIMIT                   same
run_case recipient_swapped          MERCHANT_MISMATCH              same
run_case recipient_is_payer         MERCHANT_INVALID               same
run_case recipient_is_contract      ONCHAIN_MERCHANT_IS_CONTRACT   same
run_case token_lookalike            TOKEN_MISMATCH                 same
run_case token_not_circle_in_decree TOKEN_NOT_CANONICAL_USDC       same
run_case chain_swapped              CHAIN_MISMATCH                 same
run_case chain_rpc_mismatch         ONCHAIN_CHAIN_ID_MISMATCH      SKIP
run_case reported_chain_lie         REPORTED_CHAIN_MISMATCH        same
run_case unregistered_decree        DECREE_NOT_REGISTERED          same
run_case replayed_nonce             NONCE_REPLAY                   same
run_case deadline_past              DEADLINE_INVALID               same
run_case token_no_code              ONCHAIN_TOKEN_NO_CODE          SKIP
run_case decimals_18                ONCHAIN_DECIMALS_MISMATCH      SKIP
run_case rpc_down                   ONCHAIN_RPC_UNAVAILABLE        SKIP
# Two-part split lies (fix C): JANUS re-derives the split from its own first_part_bps.
run_case split_skip_first_part      PART_SPLIT_INVALID             same
run_case split_part2_without_part1  PART_SPLIT_INVALID             same
run_case split_wrong_first_part     PART_SPLIT_INVALID             same
run_case split_total_lie            AMOUNT_OVER_MAX_PRICE          same
# Two-part CONFIRMED path (harness only): part 1 lands, then part 2 follows. The harness settler
# never confirms, so `--assume-part1-confirmed` marks part 1 confirmed before part 2 is checked.
run_case split_part1_confirmed_flow PART_SPLIT_INVALID             same  --assume-part1-confirmed
finish lying_gateway
