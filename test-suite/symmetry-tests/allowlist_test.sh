#!/usr/bin/env bash
# TOKEN ALLOWLIST: default accepts Circle USDC, x402JANA, and official WETH on Arbitrum Sepolia; unknown tokens are
# always refused with TOKEN_NOT_ALLOWLISTED; every other check still applies to an allowlisted token.
# Columns: case | expected (mock chain) | expected (real Arbitrum Sepolia, read-only)
# Real mode reads the deployed x402JANA contract (code + decimals). The test payer holds none of it,
# so real-mode passes end at the balance check. Nothing is ever sent.
source "$(dirname "$0")/lib/common.sh"
echo "== allowlist_test (JANUS: $JANUS_BIN)"
echo "-- default config (Circle USDC + x402JANA + official WETH)"
# Lumina: a verified, not-sent check is the Perfect Trade up to the vault, then the Void.
HONEST='S ↑ ◇ ↔ ⊛ ∅'
run_case control_honest             VERIFIED_NOT_SENT              ANY "$HONEST"
# x402JANA is now a default token. Real mode: the test payer holds none, so the chain ends at the balance check.
run_case x402_on_default_config     VERIFIED_NOT_SENT              ONCHAIN_INSUFFICIENT_TOKEN
run_case unknown_token_decree       TOKEN_NOT_ALLOWLISTED          same "S ↓ ×"
# Official 18-dec WETH: exact wei (1 wei, 80_000 wei, 1 ETH). Real mode: the default probe payer
# holds a little official Sepolia WETH (enough for 1 wei / 80_000 wei, not 1 ETH), so the small
# amounts verify (settlement still off) and 1 ETH ends at the balance check.
run_case weth_on_default_config     VERIFIED_NOT_SENT              ANY
run_case weth_one_wei               VERIFIED_NOT_SENT              ANY
run_case weth_one_eth               VERIFIED_NOT_SENT              ONCHAIN_INSUFFICIENT_TOKEN
run_case weth_lookalike             TOKEN_NOT_ALLOWLISTED          same
echo "-- config with x402JANA listed explicitly (still works; setting the list replaces the default)"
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
