# Sovereign Nexus

Non-custodial, three-tier agent payment system ("Sovereign Trinity") that buys data/services from
other agents over an x402-style HTTP 402 handshake and settles **USDC, x402JANA, or official WETH on Arbitrum Sepolia (testnet
only)**. Spec: [`docs/SPEC.md`](docs/SPEC.md) (v0.4). ZK plan: [`docs/ZK-ROADMAP.md`](docs/ZK-ROADMAP.md) (nothing implemented).

> **Status:** development / bridge phase. Nothing has ever been sent or settled. `settlement_enabled = false`.
> No private key exists anywhere in this repo.

## The three tiers

| Tier | Folder | Language | Job |
|---|---|---|---|
| **JANA** (The Will) | `jana-brain/` | Python | Classifies intent (keyword stub + SovereignL hook) and compiles it into a **W4Roman Decree** (binary Protobuf). Registers the decree with JANUS **directly**, then hands it to IMPER. |
| **IMPER** (The Command) — **also called HERMES** | `imper-command/` | Go | x402 handshake, seller negotiation under the four Directives, Mush data filter, builds `SettlementProposal`s for JANUS. Venice.ai ZK routing is a stub interface. |
| **JANUS** (The Law) | `janus-vault/` | Rust | Strict W4Roman parser, **Symmetry Verification** including a **mandatory independent on-chain check**, then (only if enabled) signs an ERC-20 `transfer` of an allowlisted token with the user's own key. |

**IMPER and HERMES are the same tier.** Kyleigh renamed IMPER to HERMES ("Hermes IS imper now"); the
brief's folder name `imper-command/` is kept. Config files and env vars still use the `hermes` /
`HERMES_` names.

## Layout (brief: File Organization Checklist)

```
sovereign-nexus/
├── .gitignore  README.md  docker-compose.yml  .env.example
├── shared-proto/            # Module 4 — single source of truth for the binary molds
│   ├── nexus.proto          #   W4Roman Decree messages (no free-text fields reach settlement)
│   ├── lumina.proto         #   Lumina glyph lexicon (Kyleigh's): see docs/LUMINA.md
│   ├── generated/{python,go,rust}/   # compiled stubs (committed)
│   ├── generate.sh          #   regenerates all three languages
│   └── tools/rust-gen/      #   tiny tonic-build runner used by generate.sh
├── janus-vault/             # Module 3 — Rust
│   ├── Cargo.toml
│   └── src/ main.rs  symmetry.rs  settlement.rs  parser.rs   (+ chain.rs config.rs ledger.rs vault.rs grpc.rs lumina.rs lib.rs)
├── imper-command/           # Module 2 — Go (IMPER = HERMES)
│   ├── cmd/main.go          #   x402 protocol server (gRPC Imper service)
│   ├── internal/handshake.go  internal/routing.go   (+ config/ directives/ engine/ mush/ negotiator/ mockseller/)
│   └── go.mod  go.sum
├── jana-brain/              # Module 1 — Python (kept minimal on purpose)
│   ├── src/main.py  src/w4roman_compiler.py
│   ├── requirements.in / requirements.txt   (input / hashed lock)
│   └── tests/intent_tests.py
├── test-suite/              # Module 5 — stress tests
│   ├── symmetry-tests/ lying_gateway_test.sh  mush_injection_test.sh  ghost_balance_test.sh  (+ lib/)
│   ├── test_report_template.md
│   └── reports/             #   per-run tables written by the scripts
├── scripts/ run_all_tests.sh  e2e_local.sh
└── docs/ SPEC.md  ZK-ROADMAP.md
```

## Critical path: Symmetry Verification (how the on-chain check is enforced)

Kyleigh's priority: *"If a transaction reaches the settlement phase without an independent on-chain
check in the Rust Vault, the entire security model fails."* JANUS enforces this with the type system:

1. `parser.rs` turns raw bytes into `ParsedDecree` / `ParsedProposal`. It rejects unknown fields,
   duplicate / out-of-order fields, non-canonical encodings, wrong lengths, unknown enums and oversize
   input. The same strict decoder is installed as the **gRPC codec** (`StrictCodec`), so no handler
   ever sees a leniently decoded message.
2. `symmetry.rs::verify` is the **only** constructor of `VerifiedDecree` (private fields, no
   `Default`/`Clone`). It runs offline symmetry (proposal vs the decree JANA registered directly vs
   JANUS config), then the **mandatory on-chain check over JANUS's own RPC**:
   chain id = 421614 · token is on JANUS's **token allowlist** (default: Circle USDC
   `0x75faf114eafb1BDbe2F0316DF893fd58CE46AA4d`, x402JANA `0x4D9b4ea6B9B2E629617dd3309FA90aaC6368c6Bc`,
   and official WETH `0x980B62Da83eFf3D4576C647993b0c1D7faf17c73`
   on Arbitrum Sepolia; no mainnet x402JANA) and has code · `decimals()` equals the allowlist
   entry (6 or 18; exact integer base units, never trimmed) · merchant is not a contract (unless allowlisted) · payer's live balance of that token ≥
   amount · payer's ETH ≥ `min_gas_wei` · payer's nonce. Anything IMPER *reports* about the chain
   (`ReportedChainState`) must match JANUS's own reads or the proposal is rejected (Ghost Balance).
   Any RPC error or timeout fails **closed** with a typed `RejectionReason`.
3. `settlement.rs::Settler::settle(v: VerifiedDecree)` is the only path to signing, and it consumes the
   token (one verification → at most one transfer). It also refuses unless the signer's address **is**
   the decree's payer (non-custodial) and pins the nonce JANUS observed.
4. Two `compile_fail` doctests in `src/lib.rs` prove that code outside `symmetry.rs` cannot build a
   `VerifiedDecree` (E0451) and that settlement cannot be called with a merely parsed proposal (E0308).

There is no flag that skips the check. Which tokens may be paid is JANUS config (`allowed_tokens`,
below); the default is Circle USDC, x402JANA, and official WETH on Arbitrum Sepolia, and nothing on the wire can add to it.

### Token allowlist
JANUS holds an allowlist of approved tokens, each `{chain_id, address, symbol, decimals, optional
eip712_*, optional per-token caps, eip3009}`, and defaults to **Circle USDC, the x402JANA test token,
and official WETH** on Arbitrum Sepolia (plus inert mainnet USDC and official Arbitrum One WETH
`0x82aF49447D8a07e3bd95BD0d56f35241523fBab1`). There is no mainnet x402JANA entry. A decree or
proposal for any other token is rejected with the typed `TOKEN_NOT_ALLOWLISTED` (wire value 30,
formerly `TOKEN_NOT_CANONICAL_USDC`). Pick x402JANA or WETH in JANA with `JANA_TOKEN_SYMBOL`
(otherwise `USDC_CONTRACT_ADDRESS` selects USDC). To add another token, edit
`janus-vault/config/janus.toml` (a list REPLACES the default, so re-list the tokens you want to keep).
An EIP-3009 token must set `eip712_name` and `eip712_version`; a non-3009 token (WETH) sets
`eip3009 = false`.

Settlement is a payer-signed ERC-20 `transfer` for every token. The EIP-3009 digest helper
(`janus-vault/src/eip3009.rs`) uses per-token domains and **refuses** a non-3009 token so a USDC
domain cannot be applied to WETH. USDC is name `"USD Coin"` version `"2"`; x402JANA is name
`"x402JANA"` version `"1"`. A swapped domain is refused at startup.

Rules, all fail-closed at startup: Arbitrum Sepolia (42161 only with `allow_mainnet`); `decimals` in
0..=18 (exact integer base units; 18-dec is never trimmed to 6 — see `docs/TRIM18-EXPERIMENT.md`); a
non-6-dec token must set `max_per_tx_units` / `max_daily_units` in its own base units (≤ `i64::MAX`,
because the ledger is SQLite INTEGER); the symbol `USDC` is reserved for Circle's contract and
`WETH` for the official Arbitrum WETH contracts (no look-alike can use those symbols, and the
official contracts can't be listed under another name); no duplicate address or symbol per chain; no
zero address. Daily spend is tracked per token. On every payment JANUS re-checks the entry on chain
(contract code present, `decimals()` equal) and reads the payer's balance **of that token**. IMPER
(`allowed_tokens` in `hermes.json`) and JANA (`JANA_TOKENS_FILE`, `JANA_TOKEN_SYMBOL`) keep matching
lists as early filters (IMPER refuses before contacting a seller; JANA refuses to compile the
decree). JANUS is the authority; if the lists disagree the stricter one wins. `janus-vault probe`
checks every allowlisted token's code and decimals, and `DOMAIN_SEPARATOR` only when `eip3009` is true.

**ethers-rs → alloy.** The brief says `settlement.rs` uses ethers-rs. ethers-rs is deprecated; this repo
fulfils that requirement with **alloy**, its maintained successor from the same maintainers.

## Telegram front-end (JANA)

`jana-brain/src/telegram_bot/` is an owner-only Telegram bot for JANA that runs inside the Nexus box (long polling, no webhook, no
hosted backend), with a serverless static Mini App (`jana-brain/telegram_app/`) and an optional Venice chat layer. Sends go
through the existing JANA -> IMPER/HERMES -> JANUS path and need an owner Confirm; settlement stays off. See
[`docs/TELEGRAM_BOT.md`](docs/TELEGRAM_BOT.md) and `scripts/telegram_bot.sh`.

Read-only live quotes (`/price`) are served by IMPER/HERMES on loopback `:57053` from public Coinbase, Polymarket, and
Arbitrum One (Uniswap v3) sources. Robinhood is not connected (official API needs an account). x402JANA has no market
price. No trading. See [`docs/PRICE_FEEDS.md`](docs/PRICE_FEEDS.md).

## Safety defaults

- Testnet only: JANUS allows chain `421614`. `allow_mainnet = false`; Arbitrum One (42161) is refused at startup unless explicitly enabled.
- `settlement_enabled = false`: every receipt is `not_sent`. JANUS also refuses to settle when its chain reader is a mock or unavailable.
- Signer key only from the env var named by `signer_key_env` (default `JANUS_SIGNER_PRIVATE_KEY`); never logged (Debug redacted, tested). `.env.example` has placeholders only.
- `not_sent` unless a real tx hash exists; `confirmed` only after a successful on-chain receipt.
- The stress harness (`janus-vault check`) hard-wires a `DisabledSettler`: it cannot sign or send, even against a real RPC.

## Setup

Python 3.10+, Go 1.26+, Rust 1.88+. `protoc` is only needed to regenerate stubs (generated code is committed).

```sh
# regenerate stubs after editing a .proto (needs protoc, protoc-gen-go, protoc-gen-go-grpc, grpcio-tools)
./shared-proto/generate.sh

pip install --require-hashes -r jana-brain/requirements.txt
./scripts/run_all_tests.sh        # every tier + every stress script + e2e smoke; nothing is sent
```

Read-only against real Arbitrum Sepolia (nothing is ever sent):

```sh
ARB_SEPOLIA_RPC_URL=https://sepolia-rollup.arbitrum.io/rpc ./test-suite/symmetry-tests/ghost_balance_test.sh
ARB_SEPOLIA_RPC_URL=... ./janus-vault/target/debug/janus-vault probe     # chain id, code size + decimals of every allowlisted token
```

## Test results (2026-12-02, build box, after the token allowlist)

| Suite | Result |
|---|---|
| JANUS `cargo test` | **154 passed** (59 lib unit, 10 parser, 50 symmetry/vault, 14 round-3, **12 allowlist**, 2 harness flows, 2 mTLS, 5 compile_fail doctests) |
| JANUS `cargo fmt --check`, `cargo clippy --all-targets -D warnings` | clean |
| IMPER/HERMES `gofmt`, `go vet`, `go test ./...` | **51 passed** (8 new: allowlist config + engine) |
| JANA `pytest` | **39 passed** (24 new: allowlist) |
| `lying_gateway_test.sh` / `mush_injection_test.sh` / `ghost_balance_test.sh` / `allowlist_test.sh` (mock) | **21/21**, **16/16**, **9/9**, **14/14** |
| Same scripts, real Arbitrum Sepolia, read-only | **38 + 4 skip**, **32**, **13 + 5 skip**, **26 + 2 skip**, 0 fail (skips need a state only the mock can fake) |
| `janus-vault probe --config <USDC + x402JANA + WETH>` (read-only) | chain 421614; USDC code 1798 bytes, decimals 6; x402JANA code 7088 bytes, decimals 6; official WETH `0x980B62Da83eFf3D4576C647993b0c1D7faf17c73` code 2147 bytes, decimals 18 (no EIP-3009 / domain check skipped); all endpoints agree |
| `scripts/e2e_local.sh` | default stack: `not_sent`, `symmetry_ok`, `onchain_checked`; x402JANA accepted on the default stack (`not_sent`, `symmetry_ok`, `onchain_checked`); an unlisted lookalike is still refused; Mush over gRPC refused |

## Round 1 hardening (Venice review fixes)

- **Partial settlement (A):** if part 1 confirmed and part 2 then fails (JANUS unreachable, rejected, seller does not deliver, wrong proof), IMPER reports `SETTLEMENT_STATUS_PARTIAL` with part 1's hash and amount, never `not_sent`.
- **Real-chain guard (B):** `AlloySettler::settle` refuses any attestation whose source is not a real RPC. No override. `serve` keeps its own outer guard too.
- **Two-part split (C):** proposals carry `total_amount_units`. JANUS re-derives `part1 = max(1, total*first_part_bps/10000)` itself, requires part 2 = the exact remainder, and only after part 1 is **confirmed** in its ledger. Each part can be paid once per decree. With `require_two_part = true` (shipped `janus.toml`) a splittable payment cannot arrive as a single part.
- **Pre-sign re-read (D):** right before signing, JANUS re-reads chain id, the payer's balance of the token and payer nonce. Drift => `SETTLEMENT_STATE_CHANGED`; RPC error => `ONCHAIN_RPC_UNAVAILABLE`. Nothing signed.
- **Durable ledger (E):** SQLite (`db_path`, `JANUS_DB_PATH`), `synchronous = FULL`. Burned nonces, per-decree spend, daily spend and part records survive restarts. Any ledger read/write error => `LEDGER_UNAVAILABLE`, nothing signed.

## Round 3 (Venice review fixes, re-implemented on the round-2 base)

- Receipts count only at `confirmations` depth (default 3); confirmed parts inside `reorg_window_blocks` are re-checked and go back to `submitted` on a reorg.
- Signed bytes are stored and re-broadcast unchanged when no receipt appears; stuck-tx cancel is a manual procedure (`docs/OPERATIONS.md`), not a subcommand. `janus-vault ledger-report` is read-only.
- The global vault lock is no longer held across RPC: different payers' on-chain checks overlap; ledger checks are re-run on a fresh snapshot right before burn + reserve.
- Gas: max of every endpoint's estimate and price, then the caps (one endpoint above a cap stops the send).
- Optional TLS/mTLS on every hop; JANUS refuses plaintext on a non-loopback listen address without an explicit opt-in.

## Docker

`docker-compose.yml` and the three Dockerfiles are **untested** (Docker is not installed on the build box).

## Still stubs / not built

- JANA intent classifier is keywords; SovereignL rules are a pass-through hook.
- IMPER: static seller list (no P2P discovery), simplified x402 wire format, mock seller accepts any tx hash. TLS/mTLS between tiers and the optional `ReportedChainState` reader exist (round 3, `docs/OPERATIONS.md`) but are off in the shipped configs.
- Venice.ai ZK routing: interface only (`routing.go`), returns `ErrZKRoutingNotImplemented`.
- zk-STARKs, zkVM proof of JANUS, zkTLS: not started (`docs/ZK-ROADMAP.md`).
- JANUS reloads persisted decrees on startup (round 3); the spend ledger is durable SQLite.
- `AlloySettler` (the code that would sign and send) has never run against a real chain (only against local fake JSON-RPC endpoints). The first real run is the supervised testnet send in `docs/OPERATIONS.md`.
- Lumina (`lumina.proto`, `docs/LUMINA.md`) is Kyleigh's real glyph lexicon; JANUS emits a display-only glyph trace per decree (e.g. `S ↑ ◇ ↔ ⊛ ↑`). Glyphs beyond her own are marked *proposed* until she approves them.

## Open questions

1. **Lumina glyphs**: Kyleigh to confirm the proposed meanings in `docs/LUMINA.md` (the Void `∅ ⊘`, the ⚬ ⚭ ⚮ ⚯ assignment, and the Nexus-behaviour glyphs `⟳ ⛁ ☾ ₿ ⚠`).
2. **W4Roman Decree fields**: confirm the field list in `nexus.proto` (asset vocabulary, whether JANA should always pin the merchant, decree expiry, whether `ReportedChainState` should be mandatory, versioning).
3. Proof type default (`two_part` 10%) and the 500 ms handshake timeout (carried over from v0.3).
