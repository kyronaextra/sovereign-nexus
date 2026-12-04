# Security notes

## Accepted risk: RUSTSEC-2026-0387 (crypto-bigint 0.5.5)

**Status:** accepted for testnet. **Re-check date:** 2027-01-03.

`cargo audit` reports RUSTSEC-2026-0387 (timing variability in operations that are meant to be constant-time) in `crypto-bigint 0.5.5`. JANUS pulls that crate in through **alloy 1.x → alloy-signer → elliptic-curve 0.13 → crypto-bigint 0.5.5**. A bump to alloy 2.7 was tried in a scratch tree during the 2026-12-03 baseline fixes: it still pulled crypto-bigint 0.5.5, and it broke `janus-vault/src/settlement.rs` (nontrivial API change). The bump was not kept.

The advisory is a **local timing** issue (an attacker needs to run on the same machine and observe timing of key operations). Settlement is testnet-only today (`settlement_enabled = false` by default; mainnet is refused unless `allow_mainnet` is set).

This id is ignored in `janus-vault/.cargo/audit.toml` so the accepted risk is explicit, not silent. On or before **2027-01-03**, re-run `cargo audit` and check whether alloy (or k256 / elliptic-curve) has moved to crypto-bigint >= 0.7.6. If a compatible bump exists, apply it on a branch, drop the ignore, and re-run `cargo test --locked`. Do not treat this ignore as a reason to enable mainnet settlement.
