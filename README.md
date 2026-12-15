# JANA X402

[Project website](https://janax402.onrender.com/) · [Telegram](https://t.me/JANAX402_bot) · [Mini App](https://github.com/kyronaextra/jana-app)

**Verification before payment.**

**An agent can ask to spend. JANUS decides whether the payment clears verification.**

Sovereign Nexus is the payment engine prototype behind JANAX402: 

a three-tier system for turning an agent's purchase request into a constrained, independently checked settlement proposal. The target is user controlled USDC payments on Arbitrum Sepolia through an x402-style HTTP 402 exchange.

the interface is meant to hide the complicated side of cryptocurrency that makes consumers and payee’s hesitant on transactions. 

This repository contains the Python intent layer, Go negotiation service, Rust verifier, shared Protobuf protocol, adversarial test harnesses, and the JANAX402 static website (maybe)

> **development prototype.** Settlement is disabled right now. The repository documents verification tests and read-only chain checks, but no completed settlement. I focused on JANA. bit more instead 
>  The signing path exists 

## Architecture at a glance with my mermaid flowchart 🧜‍♀️ 

```mermaid
flowchart TD
    A["JANA / Python"] -->|Register W4Roman Decree| V["JANUS / Rust"]
    A -->|Submit registered decree| H["HERMES / Go"]
    H <-->|HTTP 402 negotiation| S["Controlled seller"]
    H -->|SettlementProposal| V
    V <-->|Independent chain observations| R["RPC / testnet or mock"]
    V --> T["Typed Receipt"]
    T -->|Return result| H
    H --> A
    classDef gold fill:#15130f,stroke:#c6a36b,color:#f1ede6
    class A,H,V,T gold
```

## Why three tiers? wtf?

The component negotiating a purchase should not also get to decide that its own payment request is valid. this separates intent, negotiation, and verification so JANUS can compare a proposal against the original authorization and its own chain reads. and yes, I named each individual process after weird Greek mythology.

| Component | Source | Responsibility |
| --- | --- | --- |
| **JANA — The Will** | [jana-brain/](jana-brain/) · Python | Classifies a request, compiles a bounded authorization, & registers it directly with JANUS before contacting HERMES. |

JANA sees intent, her brother JANUS executes on the other side.

| **HERMES / IMPER — The Command** | [imper-command/](imper-command/) · Go | Negotiates with configured sellers, handles the simplified HTTP 402 exchange, and submits settlement proposals. |
| **JANUS — The Law** | [janus-vault/](janus-vault/) · Rust | Strictly parses messages, checks proposals against registered authorizations and policy, reads chain state independently, and gates settlement. |

HERMES and IMPER refer to the same service. Its directory and Protobuf service names still use `imper`.

### A purchase through the system

1. JANA converts a request such as “buy traffic data under 0.10 USDC” into a **W4Roman Decree**: a binary Protobuf message with a budget, expiry, payer, chain, token, and asset category.
2. JANA registers the decree directly with JANUS, then passes it to HERMES.
3. HERMES audits & requests seller terms, negotiates within the budget, and builds a `SettlementProposal`.
4. JANUS runs **Symmetry Verification** against the registered decree, its configuration, and its own chain reader. A missing or failed RPC check rejects the proposal.

6. A valid proposal reaches the settlement interface. With the default configuration, the result is `not_sent`; no transaction is broadcast.
7. In the implemented settlement-enabled flow, HERMES requests delivery after confirmation, checks the seller's hash commitment, and applies the **Mush** data filter. This live payment-and-delivery path remains “unvalidated.”
   (I really wanted ZP2P)

## What is implemented

- **Structured intent:** keyword classification and a SovereignL policy hook; requests compile into a closed Protobuf vocabulary with integer USDC base units.
- **Strict decoding:** rejection of unknown, duplicate, out-of-order, malformed, and oversized fields at the JANUS parsing boundary.
- **Independent verification:** chain ID, canonical testnet USDC, token decimals, merchant policy, payer balances, gas threshold, and nonce checks.
- **A typed settlement boundary:** the Rust settler accepts a `VerifiedDecree` produced by verification rather than an unchecked proposal.
- **Process-local accounting:** replay tracking and spend reservations in an in-memory ledger.
- **Validation tooling:** Python, Go, and Rust tests; malformed-message, lying-gateway, and ghost-balance scenarios; a local mock-chain smoke test.
- **Static website:** project overview; legacy market, overlay and testnet tracker utilities are outside the core product.

These controls are prototype mechanisms, not a completed security audit for anyone to use. Direct decree registration still needs authenticated service identity: the current local gRPC transport does not establish that only JANA can register an authorization.

## Current boundaries

| Area | Current state |
| --- | --- |
| Settlement | Disabled by default; Alloy signing and transfer code exists, but no successful settlement is documented….for everyone |
| Network | Arbitrum Sepolia, chain `421614`; canonical testnet USDC is pinned in JANUS. |
| x402 | Simplified exchange and mock seller; compatibility with production x402 implementations has not been established. |
| Seller discovery | Static configuration; peer-to-peer discovery is not implemented. |
| Intent and policy | Keyword classifier and minimal SovereignL hook, not a complete reasoning or policy engine. |
| Service identity | Local development gRPC without TLS or caller authentication; keep services on a trusted development network. |
| Persistence | Decrees and ledger state live in memory; restart durability and coordination across instances are unfinished. |
| ZP2P / zero knowledge | Research direction. No zkVM, zk-STARK, or zkTLS implementation; Venice routing is an unused stub interface. |
| Deployment | Docker files are provided, but the implementation guide records Docker builds as “untested”. |

The signer reads a private key from the configured environment variable and requires its address to match the decree's payer. User-controlled deployment and key handling are part of the intended non-custodial model; the address check alone does not establish custody guarantees.

## Run locally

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

## Validation record

The [implementation guide](docs/IMPLEMENTATION_GUIDE.md#recorded-validation--december-2-2026) records **39 Rust, 25 Go, and 10 Python tests passing** on December 2, 2026, alongside mock-chain stress tests, read-only Arbitrum Sepolia checks, and a local smoke test.

Those are historical results, not a fresh test run or evidence of live settlement. Scenario reports, including skipped cases, are in [test-suite/reports/](test-suite/reports/).

## Next engineering priorities

1. Authenticate service callers and secure decree registration.
2. Persist authorizations, replay protection, and spend accounting across restarts.
3. Require reported chain state on every proposal and cross-check it against JANUS's independent observations.
4. Run and retain commit-specific symmetry, lying-gateway, ghost-balance and end-to-end test results.
5. Validate one controlled traffic-data seller workflow. Keep settlement off by default; actual testnet broadcast is a separate opt-in milestone.

See the [release gates on the site deployment branch](https://github.com/kyronaextra/sovereign-nexus/blob/cursor/janax402-site-f2c1/docs/VERIFICATION_RELEASE_GATES.md). Additional assets, networks, marketplace integrations and proof work are deferred.

## Reference

- [Implementation guide](docs/IMPLEMENTATION_GUIDE.md) — source layout, verification checks, defaults, and recorded results.
- [Protocol specification](docs/SPEC.md) — message contracts and system design.
- [Zero-knowledge roadmap](docs/ZK-ROADMAP.md) — proposed proof work and unimplemented integrations.
- [Shared protocol](shared-proto/nexus.proto) — decree, proposal, receipt, and service definitions.
- [JANAX402 website](site/README.md) — pages, configuration, and static deployment.
