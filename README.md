# Sovereign Nexus

JANA X402 is the public face of Sovereign Nexus, an experimental fail-closed verification system for agent payment proposals. Agents can propose spend; JANUS independently checks the proposal against its registered authorization and chain state. Non-custodial design intent. Testnet only; settlement is off by default; verification is not a payment sent. The current testnet target is canonical USDC on Arbitrum Sepolia through a simplified x402-style exchange.

Public site: [`site/`](site/) (JanaX402).

## Architecture

| Component | Language | Responsibility |
| --- | --- | --- |
| JANA | Python | Converts intent into a structured payment authorization |
| HERMES | Go | Negotiates with a seller and submits a proposed settlement |
| JANUS | Rust | Validates authorization and independently checks chain state before settlement |

HERMES and IMPER name the same component; its folder remains `imper-command/`.

A **W4Roman Decree** is the binary Protobuf authorization. **Symmetry Verification** checks that the proposal, registered authorization, configuration and independently read chain state agree. **Mush** names the command tier's data filter.

## Engineering decisions

JANA registers authorizations directly with JANUS before forwarding them to HERMES. Registration is currently unauthenticated; direct registration alone does not establish caller identity or prevent forged decrees. Strict decoding rejects malformed messages. The Rust settlement interface requires a verified value rather than accepting an unchecked proposal.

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

## Next engineering priorities (ordered release gates)

1. **A: Authenticate RegisterDecree.** Bind a trusted JANA caller to the permitted payer and scope; deny missing/wrong credentials and HERMES registration attempts. Protect transport (mTLS or equivalent), provision and rotate credentials outside the repo. Test through gRPC, not only a helper. A local network is not an identity boundary.
2. **B: Persist decrees and ledger.** Use transactional durable storage for registered authorizations, consumed nonces, reservations and receipt state. Commit reservations before any broadcast; on uncertain submission retain them until reconciliation. Restart, crash, concurrent retry and storage failure tests must pass. No silent fallback to memory in settlement mode.
3. **C: One controlled testnet path.** CLI/agent UI → JANA → JANUS RegisterDecree → HERMES HTTP 402 negotiation → JANUS VerifyAndSettle → typed Receipt. Start with the existing traffic-data mock seller. Verify-only run must return not_sent, empty tx hash and zero amount sent. Actual broadcast requires separate explicit approval, a funded throwaway testnet key and opt-in settlement configuration. Never enable settlement by default.
4. Map the public policy lab to real verifier results in CI and publish commit-pinned sanitized evidence. Signature verification must not be advertised as an offline check: the current signer-address equality guard belongs to settlement.
5. Defer markets, OBS, token tracker, P2P discovery, Venice/ZK and multi-chain/multi-asset expansion until A–C are closed.

Glossary: JANA compiles a W4Roman Decree; HERMES (legacy name IMPER) negotiates and proposes; JANUS performs Symmetry Verification and returns a typed Receipt. A verification receipt is not a transfer; not_sent means no payment is reported sent, submitted requires a transaction hash, and confirmed requires successful on-chain confirmation. Public receipts are a publication goal, not an existing public service.

## Recorded validation

The December 2, 2026 record lists 39 Rust tests, 25 Go tests and 10 Python tests passing, plus mock-chain stress tests and read-only RPC checks. These are historical results, not a fresh validation run. Full results and skipped cases are in the [implementation guide](docs/IMPLEMENTATION_GUIDE.md).

## Documentation

- [Implementation guide](docs/IMPLEMENTATION_GUIDE.md): source layout, verification sequence, defaults, tests and open decisions.
- [Protocol specification](docs/SPEC.md).
- [Zero-knowledge roadmap](docs/ZK-ROADMAP.md).
