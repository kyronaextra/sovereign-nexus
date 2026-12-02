# Sovereign Nexus — ZP2P x402 Protocol Spec (Draft v0.4)

> v0.4 aligns the repo with the Project Brief v1.0.0 ("Sovereign Standard", brief-v2) and Kyleigh's
> priority: **Protobuf (shared-proto) and JANUS Symmetry first**, JANA intent layer later.
> Naming: the Go tier is **IMPER**, also called **HERMES** (same tier; folder `imper-command/`).

Goal: a non-custodial agent system that buys data/services from other agents and settles an allowlisted token (USDC, x402JANA, or official WETH) on
Arbitrum. Testnet (Arbitrum Sepolia, chain 421614) only until the Symmetry and Mush filters pass
stress tests and Kyleigh approves mainnet.

## 1. Architecture (Sovereign Trinity)

| Tier | Name | Language | Folder | Job |
|---|---|---|---|---|
| Will | JANA | Python | `jana-brain/` | Classifies intent, SovereignL hook, compiles a W4Roman Decree |
| Command | IMPER / HERMES | Go | `imper-command/` | x402 handshake, negotiation under the Directives, Venice.ai ZK routing (stub), builds SettlementProposals |
| Law | JANUS | Rust | `janus-vault/` | Strict W4Roman parser, Symmetry Verification + mandatory on-chain check, settlement |

## 2. W4Roman Standard (shared-proto/nexus.proto)

- Every transaction is a binary Protobuf message. No probabilistic prompts.
- **No string fields** in any message that reaches settlement logic (`W4RomanDecree`, `SettlementProposal`, `ProofRequirement`, `ReportedChainState`). Addresses are 20 raw bytes, ids/nonces 16 bytes, commitments 32 bytes, classes are enums. The user's free-text query never leaves JANA.
- JANUS accepts exactly one encoding per value: unknown fields, duplicates, out-of-order fields, explicit defaults, non-minimal varints, wrong lengths, unknown enums, missing required fields, version ≠ 1 and payloads > 4096 bytes are rejected with typed `PARSE_*` reasons. The check runs in the gRPC codec and again in the parser.
- `lumina.proto` is Kyleigh's glyph lexicon (see `docs/LUMINA.md`). The glyph trace (`Receipt.glyph_trace`, e.g. `S ↑ ◇ ↔ ⊛ ↑`) is derived from decisions JANUS already made; it is display and audit only and never gates, signs or sends anything. The owner seal ☿♊♋ is a marker, not a credential.

## 3. Flow

1. JANA classifies the request and compiles `W4RomanDecree {decree_id, intent_class, asset, priority, max_price_units, expires_at, chain_id, token, payer_address, merchant_address?}`.
2. JANA calls `Janus.RegisterDecree` **directly** (JANUS never trusts IMPER alone), then `Imper.SubmitDecree`.
3. IMPER runs the x402 handshake (HTTP 402) and the four Directives, then sends `SettlementProposal {decree_id, merchant, amount, chain_id, token, proof, proposal_nonce, deadline, part/total_parts, reported?}` to `Janus.VerifyAndSettle`.
4. JANUS: strict parse → offline symmetry → **independent on-chain check** → (only if enabled) settlement. Receipt carries status, typed reason, and every check.
5. Seller delivers after a real confirmed tx hash; IMPER verifies the sha256 commitment and runs the Mush data filter.

## 4. JANUS Symmetry Verification (critical path)

**Offline** (all run, all reported): decree registered, decree_id match, not expired, amount > 0, amount + already spent ≤ max_price, payer non-zero, merchant valid / not the payer / not deny-listed / equals the pinned merchant, chain allowed and equal to the decree, token is on JANUS's allowlist for the chain and equal to the decree, deadline valid, proposal nonce unused, per-tx and daily limits, part valid, non-zero commitment.

**On chain** (JANUS's own RPC, short-circuits on first failure, fails closed):

| # | Check | Reject reason |
|---|---|---|
| 1 | `eth_chainId` = decree chain = 421614 (42161 only if `allow_mainnet`) | `ONCHAIN_CHAIN_ID_MISMATCH`; IMPER-reported chain differs → `REPORTED_CHAIN_MISMATCH` |
| 2 | (chain id, token address) is on JANUS's token allowlist (default: Circle USDC `0x75faf114eafb1BDbe2F0316DF893fd58CE46AA4d`, x402JANA `0x4D9b4ea6B9B2E629617dd3309FA90aaC6368c6Bc`, and official WETH `0x980B62Da83eFf3D4576C647993b0c1D7faf17c73` on Arbitrum Sepolia; no mainnet x402JANA; inert mainnet USDC and WETH); `eth_getCode` non-empty | `TOKEN_NOT_ALLOWLISTED`, `ONCHAIN_TOKEN_NO_CODE` |
| 3 | `decimals()` equals the allowlist entry (6 or 18; exact integer base units, never trimmed) | `ONCHAIN_DECIMALS_MISMATCH` |
| 4 | merchant has no code (unless `merchant_contract_allowlist`) | `ONCHAIN_MERCHANT_IS_CONTRACT` |
| 5 | payer `balanceOf` ≥ amount; IMPER-reported balance must equal it | `ONCHAIN_INSUFFICIENT_TOKEN`, `GHOST_BALANCE` |
| 6 | payer ETH ≥ `min_gas_wei` (default 10^13 wei) | `ONCHAIN_INSUFFICIENT_GAS` |
| 7 | payer pending nonce; IMPER-reported nonce must equal it; settlement pins it | `REPORTED_NONCE_MISMATCH` |
| — | any RPC error / timeout (`rpc_timeout_ms`, default 5000) | `ONCHAIN_RPC_UNAVAILABLE` |

**Type-level enforcement:** only `symmetry::verify` can construct `VerifiedDecree`; `Settler::settle` only accepts (and consumes) a `VerifiedDecree`. Proven by two `compile_fail` doctests.

## 5. IMPER Diplomatic Rules (Directives) — unchanged from v0.3

1. Price Ceiling (hard cap; never asks "how much?"). 2. Quality Floor (sha256 commitment before payment; `two_part` default 10% first). 3. Privacy Mandate (no identity, keys or wallet; Venice.ai ZK routing planned, stub only). 4. Latency Timeout (`handshake_timeout_ms`, default 500 ms → Unstable, pivot to backup).

## 6. Settlement rules

- Non-custodial: JANUS signs only with the user's key from env, and only if that key's address equals the decree's `payer_address`.
- Only Arbitrum, and only tokens on JANUS's `allowed_tokens` allowlist (default: Circle USDC, x402JANA, and official WETH on Arbitrum Sepolia; decimals 0..=18 with exact integer base units; per-token caps; no mainnet x402JANA; unknown tokens are refused with `TOKEN_NOT_ALLOWLISTED`). WETH has no EIP-3009; settlement is a payer-signed ERC-20 `transfer`.
- `settlement_enabled = false` and `allow_mainnet = false` by default; settlement refused on mock/unavailable chains.
- A payment counts as sent only with a real tx hash; `confirmed` only after a successful receipt. No hash → `not_sent`.
- Per-tx and daily limits enforced in JANUS (durable SQLite ledger: nonces, per-decree and daily spend, two-part records).
- Settlement library: **alloy** (fulfils the brief's "ethers-rs"; ethers-rs is deprecated).

## 7. Stress tests (brief §4 KPIs)

`test-suite/symmetry-tests/`: `lying_gateway_test.sh` (21 cases), `mush_injection_test.sh` (16), `ghost_balance_test.sh` (9). Mock chain by default; with `ARB_SEPOLIA_RPC_URL` set they also run read-only against real Arbitrum Sepolia. The harness cannot sign or send. Report template: `test-suite/test_report_template.md`.

## 8. ZK (brief §3.2) — not started

zk-STARKs, zkVM proof of JANUS execution, zkTLS and Venice.ai ZK routing are **not implemented**. Options and status: `docs/ZK-ROADMAP.md`.

## 9. Milestone 1 (testnet)

One end-to-end run in which JANUS passes the on-chain check against real Arbitrum Sepolia and sends test USDC from a throwaway, user-controlled wallet, with the confirmed tx hash returned to JANA. **Not done.** Blocked on: repo approval, a funded throwaway testnet wallet (key in env only), and an explicit go-ahead to set `settlement_enabled = true`.

## 10. Open decisions

- Kyleigh's approval of the glyph meanings marked *proposed* in `docs/LUMINA.md`.
- W4Roman Decree field list (asset vocabulary; whether the merchant should always be pinned; whether `ReportedChainState` is mandatory; versioning policy).
- Latency timeout (default 500 ms) and proof type (default `two_part`, 10% first).
- Repo: new private `kyronaextra/sovereign-nexus` (awaiting approval).
