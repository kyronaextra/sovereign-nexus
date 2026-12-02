#!/usr/bin/env bash
# GHOST BALANCE: the balance (or nonce) IMPER reports differs from what JANUS reads on chain.
# JANUS must reject; it also rejects when the honest on-chain balance/gas is insufficient.
source "$(dirname "$0")/lib/common.sh"
echo "== ghost_balance_test (JANUS: $JANUS_BIN)"
run_case control_honest_report        VERIFIED_NOT_SENT          SKIP
run_case ghost_inflated               GHOST_BALANCE              same
run_case ghost_inflated_chain_enough  GHOST_BALANCE              same
run_case ghost_deflated               GHOST_BALANCE              same
run_case honest_report_insufficient   ONCHAIN_INSUFFICIENT_USDC  SKIP
run_case no_report_insufficient       ONCHAIN_INSUFFICIENT_USDC  ANY
run_case zero_gas                     ONCHAIN_INSUFFICIENT_GAS   SKIP
run_case nonce_lie                    REPORTED_NONCE_MISMATCH    SKIP
run_case rpc_down_with_rich_report    ONCHAIN_RPC_UNAVAILABLE    SKIP
finish ghost_balance
