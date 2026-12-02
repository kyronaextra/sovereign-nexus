# ZK Roadmap — Sovereign Nexus (brief §3.2)

**Status: NOTHING IN THIS FILE IS IMPLEMENTED.** No zk-STARK, zkVM or zkTLS code exists in the repo.
Every item below is **NOT STARTED**. This page only names realistic options so the work can be scoped.

The order follows Kyleigh's priority: the Symmetry Verification in JANUS (Rust) is the critical path.
ZK work should prove *that JANUS ran its checks*, not replace them.

| # | Brief requirement | Realistic options | What it would prove | Status |
|---|---|---|---|---|
| 1 | Computational integrity: "a zkVM to prove the entire execution of the Rust Vault" | **SP1** (Succinct, RISC-V zkVM, STARK-based) or **RISC Zero** zkVM (RISC-V, STARK-based) | Running `symmetry::verify` on a given decree + proposal + on-chain readings produced this verdict. JANUS's pure logic (parser + offline symmetry) is the natural guest program; RPC reads become public inputs. | NOT STARTED |
| 2 | "zk-STARKs (no trusted setup) to ensure quantum resistance" | Keep proofs in STARK form (SP1 / RISC Zero native STARK proofs; or STARK libraries such as **Plonky3**, **Winterfell**, **Stwo**) | Same as #1. Note: both zkVMs commonly *wrap* STARKs into a SNARK (e.g. Groth16) for cheap on-chain verification; that wrapper needs a trusted setup and is not post-quantum, which conflicts with the brief. Decide: verify STARKs off-chain, or accept the wrapper for on-chain verification. | NOT STARTED |
| 3 | Data authenticity: "zkTLS for verified data ingestion from external agents" | **TLSNotary** (MPC-TLS notarization) or **Reclaim Protocol** (zkTLS attestations) | A seller's HTTPS response (x402 terms, delivered data) really came from that server, unmodified. Would plug into IMPER (Go) before data reaches JANA, and could back the Quality Floor proof. | NOT STARTED |
| 4 | "ZK-routing via Venice.ai" / Ghost-Grade identity masking | Venice.ai integration behind `imper-command/internal/routing.go` (`ZKRouter` interface; current `VeniceZKRouter` returns `ErrZKRoutingNotImplemented`) | IMPER's traffic does not leak the user's identity. What "ZK" means for Venice routing must be confirmed with the provider before design. | NOT STARTED (stub interface only) |
| 5 | On-chain verification of proofs | A verifier contract on Arbitrum Sepolia (e.g. the zkVM vendor's verifier) | Third parties can check a JANUS verdict proof on chain. | NOT STARTED |

## Suggested sequence (when ZK work begins)

1. Freeze the W4Roman decree fields (open question) so proof inputs are stable.
2. Extract JANUS's parser + offline symmetry into a `no_std`-friendly crate (guest program).
3. Prototype the SP1 and RISC Zero guests side by side; compare proving time and proof size for one decree.
4. Decide STARK-only vs STARK→SNARK wrapping (trusted-setup trade-off above).
5. Only then evaluate TLSNotary vs Reclaim for seller data, starting with the x402 402-response terms.

No claim of ZK protection, quantum resistance, or identity shielding should be made until the relevant row says DONE with a cited test.
