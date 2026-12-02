# allowlist — 2026-12-02 05:15 PST

Mode: mock chain + real Arbitrum Sepolia (read-only). Nothing sent.

| mode | case | expected | got | result |
|---|---|---|---|---|
| mock | control_honest | VERIFIED_NOT_SENT | VERIFIED_NOT_SENT | PASS |
| real | control_honest | ANY | VERIFIED_NOT_SENT | PASS |
| mock | x402_on_default_config | TOKEN_NOT_ALLOWLISTED | TOKEN_NOT_ALLOWLISTED | PASS |
| real | x402_on_default_config | TOKEN_NOT_ALLOWLISTED | TOKEN_NOT_ALLOWLISTED | PASS |
| mock | unknown_token_decree | TOKEN_NOT_ALLOWLISTED | TOKEN_NOT_ALLOWLISTED | PASS |
| real | unknown_token_decree | TOKEN_NOT_ALLOWLISTED | TOKEN_NOT_ALLOWLISTED | PASS |
| mock | control_honest | VERIFIED_NOT_SENT | VERIFIED_NOT_SENT | PASS |
| real | control_honest | ANY | VERIFIED_NOT_SENT | PASS |
| mock | x402_allowlisted | VERIFIED_NOT_SENT | VERIFIED_NOT_SENT | PASS |
| real | x402_allowlisted | ONCHAIN_INSUFFICIENT_TOKEN | ONCHAIN_INSUFFICIENT_TOKEN | PASS |
| mock | x402_unknown_still_refused | TOKEN_NOT_ALLOWLISTED | TOKEN_NOT_ALLOWLISTED | PASS |
| real | x402_unknown_still_refused | TOKEN_NOT_ALLOWLISTED | TOKEN_NOT_ALLOWLISTED | PASS |
| mock | x402_proposal_swapped_to_usdc | TOKEN_MISMATCH | TOKEN_MISMATCH | PASS |
| real | x402_proposal_swapped_to_usdc | TOKEN_MISMATCH | TOKEN_MISMATCH | PASS |
| mock | x402_proposal_swapped_to_unknown | TOKEN_MISMATCH | TOKEN_MISMATCH | PASS |
| real | x402_proposal_swapped_to_unknown | TOKEN_MISMATCH | TOKEN_MISMATCH | PASS |
| mock | x402_wrong_chain | CHAIN_NOT_ALLOWED | CHAIN_NOT_ALLOWED | PASS |
| real | x402_wrong_chain | CHAIN_NOT_ALLOWED | CHAIN_NOT_ALLOWED | PASS |
| mock | x402_no_code | ONCHAIN_TOKEN_NO_CODE | ONCHAIN_TOKEN_NO_CODE | PASS |
| mock | x402_decimals_18 | ONCHAIN_DECIMALS_MISMATCH | ONCHAIN_DECIMALS_MISMATCH | PASS |
| mock | x402_insufficient | ONCHAIN_INSUFFICIENT_TOKEN | ONCHAIN_INSUFFICIENT_TOKEN | PASS |
| real | x402_insufficient | ONCHAIN_INSUFFICIENT_TOKEN | ONCHAIN_INSUFFICIENT_TOKEN | PASS |
| mock | x402_usdc_rich_but_no_x402 | ONCHAIN_INSUFFICIENT_TOKEN | ONCHAIN_INSUFFICIENT_TOKEN | PASS |
| real | x402_usdc_rich_but_no_x402 | ONCHAIN_INSUFFICIENT_TOKEN | ONCHAIN_INSUFFICIENT_TOKEN | PASS |
| mock | x402_ghost_balance | GHOST_BALANCE | GHOST_BALANCE | PASS |
| real | x402_ghost_balance | GHOST_BALANCE | GHOST_BALANCE | PASS |

**PASS 26 / FAIL 0 / SKIP 2**
