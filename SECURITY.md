# Security notes

## Accepted risk: RUSTSEC-2026-0387 (crypto-bigint 0.5.5)

**Status:** accepted for testnet. **Re-check date:** 2027-01-03.

`cargo audit` reports RUSTSEC-2026-0387 (timing variability in operations that are meant to be constant-time) in `crypto-bigint 0.5.5`. JANUS pulls that crate in through **alloy 1.8.3 (latest 1.x) → alloy-signer → elliptic-curve 0.13.8 → crypto-bigint 0.5.5** (also via k256 0.13.4). On 2026-12-03, `cargo update -p crypto-bigint` and `cargo update -p alloy` changed nothing; `cargo update -p crypto-bigint --precise 0.7.11` failed because elliptic-curve 0.13.8 requires `crypto-bigint = "^0.5"`. Latest alloy is 2.7.0; **alloy-signer 2.7.0 still depends on elliptic-curve ^0.13 and k256 ^0.13**, so a breaking alloy 2 bump would still pull 0.5.5 and would not clear the advisory (it also breaks `janus-vault/src/settlement.rs`). The bump was not kept. A real fix needs alloy (or k256 / elliptic-curve) to move to elliptic-curve 0.14 / crypto-bigint >= 0.7.6.

The advisory is a **local timing** issue (an attacker needs to run on the same machine and observe timing of key operations). Settlement is testnet-only today (`settlement_enabled = false` by default; mainnet is refused unless `allow_mainnet` is set).

This id is ignored in `janus-vault/.cargo/audit.toml` so the accepted risk is explicit, not silent. On or before **2027-01-03**, re-run `cargo audit` and check whether alloy (or k256 / elliptic-curve) has moved to crypto-bigint >= 0.7.6. If a compatible bump exists, apply it on a branch, drop the ignore, and re-run `cargo test --locked`. Do not treat this ignore as a reason to enable mainnet settlement.
