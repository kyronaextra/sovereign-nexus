# allowlist — 2026-12-02 06:57 PST

Mode: mock chain + real Arbitrum Sepolia (read-only). Nothing sent.

| mode | case | expected | got | glyph trace | result |
|---|---|---|---|---|---|
| mock | control_honest | VERIFIED_NOT_SENT | VERIFIED_NOT_SENT | S ↑ ◇ ↔ ⊛ ∅ | PASS |
| real | control_honest | ANY | VERIFIED_NOT_SENT | S ↑ ◇ ↔ ⊛ ∅ | PASS |
| mock | x402_on_default_config | VERIFIED_NOT_SENT | VERIFIED_NOT_SENT | S ↑ ◇ ↔ ⊛ ∅ | PASS |
| real | x402_on_default_config | ONCHAIN_INSUFFICIENT_TOKEN | ONCHAIN_INSUFFICIENT_TOKEN | S ↑ ◇ ↓↔ × | PASS |
| mock | unknown_token_decree | TOKEN_NOT_ALLOWLISTED | TOKEN_NOT_ALLOWLISTED | S ↓ × | PASS |
| real | unknown_token_decree | TOKEN_NOT_ALLOWLISTED | TOKEN_NOT_ALLOWLISTED | S ↓ × | PASS |
| mock | weth_on_default_config | VERIFIED_NOT_SENT | VERIFIED_NOT_SENT | S ↑ ◇ ↔ ⊛ ∅ | PASS |
| real | weth_on_default_config | ANY | VERIFIED_NOT_SENT | S ↑ ◇ ↔ ⊛ ∅ | PASS |
| mock | weth_one_wei | VERIFIED_NOT_SENT | VERIFIED_NOT_SENT | S ↑ ◇ ↔ ⊛ ∅ | PASS |
| real | weth_one_wei | ANY | VERIFIED_NOT_SENT | S ↑ ◇ ↔ ⊛ ∅ | PASS |
| mock | weth_one_eth | VERIFIED_NOT_SENT | VERIFIED_NOT_SENT | S ↑ ◇ ↔ ⊛ ∅ | PASS |
| real | weth_one_eth | ONCHAIN_INSUFFICIENT_TOKEN | ONCHAIN_INSUFFICIENT_TOKEN | S ↑ ◇ ↓↔ × | PASS |
| mock | weth_lookalike | TOKEN_NOT_ALLOWLISTED | TOKEN_NOT_ALLOWLISTED | S ↓ × | PASS |
| real | weth_lookalike | TOKEN_NOT_ALLOWLISTED | TOKEN_NOT_ALLOWLISTED | S ↓ × | PASS |
| mock | control_honest | VERIFIED_NOT_SENT | VERIFIED_NOT_SENT | S ↑ ◇ ↔ ⊛ ∅ | PASS |
| real | control_honest | ANY | VERIFIED_NOT_SENT | S ↑ ◇ ↔ ⊛ ∅ | PASS |
| mock | x402_allowlisted | VERIFIED_NOT_SENT | VERIFIED_NOT_SENT | S ↑ ◇ ↔ ⊛ ∅ | PASS |
| real | x402_allowlisted | ONCHAIN_INSUFFICIENT_TOKEN | ONCHAIN_INSUFFICIENT_TOKEN | S ↑ ◇ ↓↔ × | PASS |
| mock | x402_unknown_still_refused | TOKEN_NOT_ALLOWLISTED | TOKEN_NOT_ALLOWLISTED | S ↓ × | PASS |
| real | x402_unknown_still_refused | TOKEN_NOT_ALLOWLISTED | TOKEN_NOT_ALLOWLISTED | S ↓ × | PASS |
| mock | x402_proposal_swapped_to_usdc | TOKEN_MISMATCH | TOKEN_MISMATCH | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| real | x402_proposal_swapped_to_usdc | TOKEN_MISMATCH | TOKEN_MISMATCH | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| mock | x402_proposal_swapped_to_unknown | TOKEN_MISMATCH | TOKEN_MISMATCH | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| real | x402_proposal_swapped_to_unknown | TOKEN_MISMATCH | TOKEN_MISMATCH | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| mock | x402_wrong_chain | CHAIN_NOT_ALLOWED | CHAIN_NOT_ALLOWED | S ↓ × | PASS |
| real | x402_wrong_chain | CHAIN_NOT_ALLOWED | CHAIN_NOT_ALLOWED | S ↓ × | PASS |
| mock | x402_no_code | ONCHAIN_TOKEN_NO_CODE | ONCHAIN_TOKEN_NO_CODE | S ↑ ◇ ↓↔ × | PASS |
| mock | x402_decimals_18 | ONCHAIN_DECIMALS_MISMATCH | ONCHAIN_DECIMALS_MISMATCH | S ↑ ◇ ↓↔ × | PASS |
| mock | x402_insufficient | ONCHAIN_INSUFFICIENT_TOKEN | ONCHAIN_INSUFFICIENT_TOKEN | S ↑ ◇ ↓↔ × | PASS |
| real | x402_insufficient | ONCHAIN_INSUFFICIENT_TOKEN | ONCHAIN_INSUFFICIENT_TOKEN | S ↑ ◇ ↓↔ × | PASS |
| mock | x402_usdc_rich_but_no_x402 | ONCHAIN_INSUFFICIENT_TOKEN | ONCHAIN_INSUFFICIENT_TOKEN | S ↑ ◇ ↓↔ × | PASS |
| real | x402_usdc_rich_but_no_x402 | ONCHAIN_INSUFFICIENT_TOKEN | ONCHAIN_INSUFFICIENT_TOKEN | S ↑ ◇ ↓↔ × | PASS |
| mock | x402_ghost_balance | GHOST_BALANCE | GHOST_BALANCE | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |
| real | x402_ghost_balance | GHOST_BALANCE | GHOST_BALANCE | S ↑ ◇ ↓↔ × ❽ ⚠☠ | PASS |

**PASS 34 / FAIL 0 / SKIP 2**
