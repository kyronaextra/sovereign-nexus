# Sovereign Nexus

A prototype for letting software agents request purchases while a separate verifier controls whether settlement is allowed. The target is non-custodial USDC payments on Arbitrum Sepolia through an x402-style HTTP 402 exchange.

Public site: [`site/`](site/) (JanaX402).

## Architecture

| Component | Language | Responsibility |
| --- | --- | --- |
| JANA | Python | Converts intent into a structured payment authorization |
| HERMES / IMPER | Go | Negotiates with a seller and submits a proposed settlement |
| JANUS | Rust | Validates authorization and independently checks chain state before settlement |

HERMES and IMPER name the same component; its folder remains `imper-command/`.

A **W4Roman Decree** is the binary Protobuf authorization. **Symmetry Verification** checks that the proposal, registered authorization, configuration and independently read chain state agree. **Mush** names the command tier's data filter.

## Engineering decisions

JANA registers authorizations directly with JANUS so the command tier cannot substitute its own. Strict decoding rejects malformed messages. The Rust settlement interface requires a verified value rather than accepting an unchecked proposal.

## Run validation

Requirements: Python 3.10+, Go 1.26+ and Rust 1.88+.

```sh
pip install -r jana-brain/requirements.txt
./scripts/run_all_tests.sh
```

Generated Protobuf bindings are committed. Regenerate them only after schema changes; tool requirements and read-only RPC checks are in the [implementation guide](docs/IMPLEMENTATION_GUIDE.md).

## Current status

Settlement is disabled by default: `settlement_enabled = false`. No completed settlement is recorded in the project documentation. The signing implementation has not been exercised, and Docker builds remain untested.

Intent classification is keyword-based. Seller discovery and x402 handling are simplified; inter-service TLS and persistent ledger storage remain unfinished. Venice ZK routing is an interface only. Zero-knowledge proofs are not implemented.

## Recorded validation

The December 2, 2026 record lists 39 Rust tests, 25 Go tests and 10 Python tests passing, plus mock-chain stress tests and read-only RPC checks. These are historical results, not a fresh validation run. Full results and skipped cases are in the [implementation guide](docs/IMPLEMENTATION_GUIDE.md).

## Documentation

- [Implementation guide](docs/IMPLEMENTATION_GUIDE.md): source layout, verification sequence, defaults, tests and open decisions.
- [Protocol specification](docs/SPEC.md).
- [Zero-knowledge roadmap](docs/ZK-ROADMAP.md).
