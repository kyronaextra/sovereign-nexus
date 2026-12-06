# JANAX402 · Sovereign Nexus

**Bounded authorization and independent verification for agent payments.**

An agent can negotiate a purchase. Whether it gets to spend is a separate decision.

Sovereign Nexus is the payment-engine prototype behind JANAX402: Python for intent, Go for negotiation, and Rust for verification. It targets user-controlled USDC payments on Arbitrum Sepolia through an x402-style HTTP 402 exchange.

JANA compiles the request into a bounded authorization. HERMES negotiates with the seller. JANUS checks the proposal against the original authorization, policy, and independent chain reads before it can reach settlement.

**The agent's confidence is not a payment credential.**

Three services. Separate responsibilities. Yes, the mythology is intentional.

> **Development prototype.** Settlement is disabled by default. The repository documents verification tests and read-only chain checks, but no completed settlement. The signing path exists and has not been exercised in the recorded validation.

## Architecture · nobody approves their own homework

The component negotiating a purchase should not also get to decide that its own payment request is valid. Sovereign Nexus separates intent, negotiation, and verification so JANUS can compare a proposal against the original authorization and its own chain reads.

| Component | Source | Responsibility |
| --- | --- | --- |
| **JANA — The Will** | [jana-brain/](jana-brain/) · Python | Classifies a request, compiles a bounded authorization, and registers it directly with JANUS before contacting HERMES. |
| **HERMES / IMPER — The Command** | [imper-command/](imper-command/) · Go | Negotiates with configured sellers, handles the simplified HTTP 402 exchange, and submits settlement proposals. |
| **JANUS — The Law** | [janus-vault/](janus-vault/) · Rust | Strictly parses messages, checks proposals against registered authorizations and policy, reads chain state independently, and gates settlement. |

HERMES and IMPER refer to the same service. Its directory and Protobuf service names still use `imper`.

### Authorization to settlement

1. JANA converts a request such as “buy traffic data under 0.10 USDC” into a **W4Roman Decree**: a binary Protobuf message with a budget, expiry, payer, chain, token, and asset category.
2. JANA registers the decree directly with JANUS, then passes it to HERMES.
3. HERMES requests seller terms, negotiates within the budget, and builds a `SettlementProposal`.
4. JANUS runs **Symmetry Verification** against the registered decree, its configuration, and its own chain reader. A missing or failed RPC check rejects the proposal.
5. A valid proposal reaches the settlement interface. With the default configuration, the result is `not_sent`; no transaction is broadcast.
6. In the implemented settlement-enabled flow, HERMES requests delivery after confirmation, checks the seller's hash commitment, and applies the **Mush** data filter. This live payment-and-delivery path remains unvalidated.

## What's actually in the repo

- **Structured intent:** keyword classification and a SovereignL policy hook; requests compile into a closed Protobuf vocabulary with integer USDC base units.
- **Strict decoding:** rejection of unknown, duplicate, out-of-order, malformed, and oversized fields at the JANUS parsing boundary.
- **Independent verification:** chain ID, canonical testnet USDC, token decimals, merchant policy, payer balances, gas threshold, and nonce checks.
- **A typed settlement boundary:** the Rust settler accepts a `VerifiedDecree` produced by verification rather than an unchecked proposal.
- **Process-local accounting:** replay tracking and spend reservations in an in-memory ledger.
- **Validation tooling:** Python, Go, and Rust tests; malformed-message, lying-gateway, and ghost-balance scenarios; a local mock-chain smoke test.
- **Static web tools:** market views, an OBS overlay builder, and a testnet token tracker.

These controls are prototype mechanisms, not a completed security audit. Direct decree registration still needs authenticated service identity: the current local gRPC transport does not establish that only JANA can register an authorization.

## Current constraints

| Area | Current state |
| --- | --- |
| Settlement | Disabled by default; Alloy signing and transfer code exists, but no successful settlement is documented. |
| Network | Arbitrum Sepolia, chain `421614`; canonical testnet USDC is pinned in JANUS. |
| x402 | Simplified exchange and mock seller; compatibility with production x402 implementations has not been established. |
| Seller discovery | Static configuration; peer-to-peer discovery is not implemented. |
| Intent and policy | Keyword classifier and minimal SovereignL hook, not a complete reasoning or policy engine. |
| Service identity | Local development gRPC without TLS or caller authentication; keep services on a trusted development network. |
| Persistence | Decrees and ledger state live in memory; restart durability and coordination across instances are unfinished. |
| ZP2P / zero knowledge | Research direction. No zkVM, zk-STARK, or zkTLS implementation; Venice routing is an unused stub interface. |
| Deployment | Docker files are provided, but the implementation guide records Docker builds as untested. |

The signer reads a private key from the configured environment variable and requires its address to match the decree's payer. User-controlled deployment and key handling are part of the intended non-custodial model; the address check alone does not establish custody guarantees.

## Run it yourself

### Website preview

The website is plain HTML, CSS, and JavaScript. It needs no backend or wallet connection.

From the repository root:

```sh
sh site/scripts/check.sh
python3 -m http.server 47321 --bind 127.0.0.1 --directory site/public
```

Open <http://127.0.0.1:47321/>. Install Node.js 18+ to include JavaScript syntax and logic checks; without Node, the script only checks required files.

| Page | Purpose |
| --- | --- |
| `/` | Project overview and architecture |
| `/markets/` | Read-only Coinbase market data and Polymarket probabilities |
| `/streamers/` | OBS overlay builder and simulated x402 access flow |
| `/overlay/` | Transparent browser source for OBS |
| `/tracker/` | “Where's JANA” testnet holder and transfer tracker |

The website does not connect wallets or settle payments. The **x402JANA testnet token shown by the tracker is separate from the USDC used by the payment-engine design**.

See [site/README.md](site/README.md) for public-data configuration and deployment through [site/render.yaml](site/render.yaml).

### Engine validation

Requirements: Bash, Python 3.10+, Go 1.26+, and Rust 1.88+. Generated Protobuf bindings are committed; `protoc` is only needed when regenerating them.

```sh
python3 -m venv .venv
. .venv/bin/activate
python -m pip install -r jana-brain/requirements.txt

# The runner invokes these scripts directly; a fresh checkout needs execute permissions.
chmod +x scripts/*.sh test-suite/symmetry-tests/*.sh
PYTHON=python bash scripts/run_all_tests.sh
```

The runner covers the engine tiers, adversarial scripts, and local smoke test. The smoke test uses a mock seller and mock chain with settlement disabled. Its expected receipt includes `not_sent`, `symmetry_ok: true`, and `onchain_checked: true`; the last field refers to the mock chain in this test, not a live transaction.

If `ARB_SEPOLIA_RPC_URL` is set, the stress scripts also perform read-only checks against that endpoint. The `janus-vault check` harness hard-wires a disabled settler and cannot broadcast.

### Compile a request without starting services

After installing the Python dependencies:

```sh
USDC_CONTRACT_ADDRESS=0x75faf114eafb1BDbe2F0316DF893fd58CE46AA4d \
JANA_PAYER_ADDRESS=0x00000000000000000000000000000000000000aa \
python jana-brain/src/main.py "buy traffic data under 0.10 USDC" --dry-run
```

This prints the encoded decree and byte count. The payer above is a public fixture address. No private key, RPC connection, or transfer is needed.

## Show me the tests

The [implementation guide](docs/IMPLEMENTATION_GUIDE.md#recorded-validation--december-2-2026) records **39 Rust, 25 Go, and 10 Python tests passing** on December 2, 2026, alongside mock-chain stress tests, read-only Arbitrum Sepolia checks, and a local smoke test.

Those are historical results, not a fresh test run or evidence of live settlement. Scenario reports, including skipped cases, are in [test-suite/reports/](test-suite/reports/).

## Next milestones

1. Authenticate service callers and secure decree registration.
2. Persist authorizations, replay protection, and spend accounting across restarts.
3. Validate the signing, receipt, and delivery paths on testnet, including partial-payment failures.
4. Establish x402 interoperability with real sellers and explicit protocol-version tests.
5. Implement and evaluate the proof work separately from the core verification path.

## Direction & collaboration

I'm building JANA because “the agent said it was fine” is a deeply unserious payment policy. I want agents to buy data and services within explicit limits, with verification enforced outside the negotiating agent. The next proof point is a reproducible end-to-end testnet payment and delivery flow.

I'm 23, nosy about infrastructure, and very interested in who actually gets to say yes when software wants to spend your money.

I'm interested in technical collaborators, integration partners, and early backers who understand the work between a prototype and infrastructure people can trust. Useful conversations start with the protocol, the failure modes, and what it takes to reach the next milestone.

I'm sharing this work in good faith: the architecture, the experiments, the limitations, and enough detail to question what I've built. If you find a bug, bring the reproduction. If you disagree with a design choice, bring the reasoning. I like a useful argument.

And yes, I will be gatekeeping later. Future releases, hosted tools, and access may be more selective. Sharing my process today is not a promise to publish every next move.

For now: read the code, ask good questions, and please distinguish a passing test from a working payment network. I do.

## Reference

- [Implementation guide](docs/IMPLEMENTATION_GUIDE.md) — source layout, verification checks, defaults, and recorded results.
- [Protocol specification](docs/SPEC.md) — message contracts and system design.
- [Zero-knowledge roadmap](docs/ZK-ROADMAP.md) — proposed proof work and unimplemented integrations.
- [Shared protocol](shared-proto/nexus.proto) — decree, proposal, receipt, and service definitions.
- [JANAX402 website](site/README.md) — pages, configuration, and static deployment.
