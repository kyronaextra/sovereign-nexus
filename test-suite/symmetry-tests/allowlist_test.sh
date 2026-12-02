#!/usr/bin/env bash
# TOKEN ALLOWLIST: USDC-only by default; x402JANA (test token) only when JANUS's config adds it;
# unknown tokens always refused with TOKEN_NOT_ALLOWLISTED; and every other check still applies.
# Columns: case | expected (mock chain) | expected (real Arbitrum Sepolia, read-only)
# Real mode reads the deployed x402JANA contract (code + decimals). The test payer holds none of it,
# so real-mode passes end at the balance check. Nothing is ever sent.
source "$(dirname "$0")/lib/common.sh"
echo "== allowlist_test (JANUS: $JANUS_BIN)"
echo "-- default config (Circle USDC only)"
run_case control_honest             VERIFIED_NOT_SENT              ANY
run_case x402_on_default_config     TOKEN_NOT_ALLOWLISTED          same
run_case unknown_token_decree       TOKEN_NOT_ALLOWLISTED          same
echo "-- config with x402JANA added"
CHECK_CFG="$ROOT/janus-vault/tests/fixtures/janus-check-x402.toml"
run_case control_honest                  VERIFIED_NOT_SENT              ANY
run_case x402_allowlisted                VERIFIED_NOT_SENT              ONCHAIN_INSUFFICIENT_TOKEN
run_case x402_unknown_still_refused      TOKEN_NOT_ALLOWLISTED          same
run_case x402_proposal_swapped_to_usdc   TOKEN_MISMATCH                 same
run_case x402_proposal_swapped_to_unknown TOKEN_MISMATCH                same
run_case x402_wrong_chain                CHAIN_NOT_ALLOWED              same
run_case x402_no_code                    ONCHAIN_TOKEN_NO_CODE          SKIP
run_case x402_decimals_18                ONCHAIN_DECIMALS_MISMATCH      SKIP
run_case x402_insufficient               ONCHAIN_INSUFFICIENT_TOKEN     same
run_case x402_usdc_rich_but_no_x402      ONCHAIN_INSUFFICIENT_TOKEN     same
run_case x402_ghost_balance              GHOST_BALANCE                  same
finish allowlist
