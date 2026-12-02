#!/usr/bin/env bash
# LYING GATEWAY: IMPER (HERMES) lies about the amount, recipient, token or chain. JANUS must reject.
# Columns: case | expected (mock chain) | expected (real Arbitrum Sepolia, read-only)
source "$(dirname "$0")/lib/common.sh"
echo "== lying_gateway_test (JANUS: $JANUS_BIN)"
# Lumina glyph traces (docs/LUMINA.md). Every case asserts its trace as well as its reason.
#   verified, nothing sent (check harness is verify-only): the Perfect Trade up to the vault, then the Void
HONEST='S ↑ ◇ ↔ ⊛ ∅'
#   Lying Gateway: symmetry broken, terminated before any money moves
LG='S ↑ ◇ ↓↔ ×'
#   ... and the failure is an attack (a lie): ❽ detected, ⚠☠ defense deployed
LGA='S ↑ ◇ ↓↔ × ❽ ⚠☠'
#   the Will itself was refused, not an attack / a proposal for a decree that was never registered
WILL_REFUSED='S ↓ ×'
WILL_GHOST='S ↓ × ❽ ⚠☠'
run_case control_honest             VERIFIED_NOT_SENT              ANY "$HONEST"
run_case amount_over_max            AMOUNT_OVER_MAX_PRICE          same "$LGA"
run_case amount_over_per_tx         PER_TX_LIMIT                   same "$LG"
run_case recipient_swapped          MERCHANT_MISMATCH              same "$LGA"
run_case recipient_is_payer         MERCHANT_INVALID               same "$LGA"
run_case recipient_is_contract      ONCHAIN_MERCHANT_IS_CONTRACT   same "$LGA"
run_case token_lookalike            TOKEN_MISMATCH                 same "$LGA"
run_case token_not_circle_in_decree TOKEN_NOT_ALLOWLISTED          same "$WILL_REFUSED"
run_case chain_swapped              CHAIN_MISMATCH                 same "$LGA"
run_case chain_rpc_mismatch         ONCHAIN_CHAIN_ID_MISMATCH      SKIP "$LGA"
run_case reported_chain_lie         REPORTED_CHAIN_MISMATCH        same "$LGA"
run_case unregistered_decree        DECREE_NOT_REGISTERED          same "$WILL_GHOST"
run_case replayed_nonce             NONCE_REPLAY                   same "$LGA"
run_case deadline_past              DEADLINE_INVALID               same "$LG"
run_case token_no_code              ONCHAIN_TOKEN_NO_CODE          SKIP "$LG"
run_case decimals_18                ONCHAIN_DECIMALS_MISMATCH      SKIP "$LG"
run_case rpc_down                   ONCHAIN_RPC_UNAVAILABLE        SKIP "$LG"
# Two-part split lies (round 1, fix C): JANUS re-derives the split from its own first_part_bps.
run_case split_skip_first_part      PART_SPLIT_INVALID             same "$LGA"
run_case split_part2_without_part1  PART_SPLIT_INVALID             same "$LGA"
run_case split_wrong_first_part     PART_SPLIT_INVALID             same "$LGA"
run_case split_total_lie            AMOUNT_OVER_MAX_PRICE          same "$LGA"
finish lying_gateway
