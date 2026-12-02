#!/usr/bin/env bash
# GHOST BALANCE: the balance (or nonce) IMPER reports differs from what JANUS reads on chain.
# JANUS must reject; it also rejects when the honest on-chain balance/gas is insufficient.
source "$(dirname "$0")/lib/common.sh"
echo "== ghost_balance_test (JANUS: $JANUS_BIN)"
# Lumina glyph traces (docs/LUMINA.md): every case asserts its trace as well as its reason.
HONEST='S ↑ ◇ ↔ ⊛ ∅'            # verified, nothing sent (verify-only harness)
LG='S ↑ ◇ ↓↔ ×'                 # symmetry not established, terminated; no lie shown
LGA='S ↑ ◇ ↓↔ × ❽ ⚠☠'           # ...and the failure is an attack
run_case control_honest_report        VERIFIED_NOT_SENT          SKIP "$HONEST"
run_case ghost_inflated               GHOST_BALANCE              same "$LGA"
run_case ghost_inflated_chain_enough  GHOST_BALANCE              same "$LGA"
run_case ghost_deflated               GHOST_BALANCE              same "$LGA"
run_case honest_report_insufficient   ONCHAIN_INSUFFICIENT_TOKEN SKIP "$LG"
run_case no_report_insufficient       ONCHAIN_INSUFFICIENT_TOKEN ANY "$LG"
run_case zero_gas                     ONCHAIN_INSUFFICIENT_GAS   SKIP "$LG"
run_case nonce_lie                    REPORTED_NONCE_MISMATCH    SKIP "$LGA"
run_case rpc_down_with_rich_report    ONCHAIN_RPC_UNAVAILABLE    SKIP "$LG"
finish ghost_balance
