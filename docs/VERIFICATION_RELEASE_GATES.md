# Verification release gates

Status: proposed acceptance criteria, not completed implementation or fresh test evidence. The canonical public homepage is site/public/index.html. JANA X402 is the public face; Sovereign Nexus is the engine.

## A — Authenticated decree registration (blocking B and C)

Authenticate JANA at the gRPC boundary using a dedicated client identity and protected transport (mTLS preferred). Explicitly authorize that identity for RegisterDecree and its configured payer/scope; the HERMES identity may submit proposals but may not register decrees. Fail closed if identity/config is missing or invalid. Do not trust a caller-supplied identity header. Keep credentials out of source and logs. Document certificate issuance, rotation and revocation, trust roots, local test certificates and payer binding. The local CLI check harness must remain verify-only; it is not a network authorization bypass.

Acceptance tests: missing identity, untrusted identity, HERMES identity, wrong payer, valid JANA identity, expired credential, malformed request, duplicate decree. Denied registrations must leave no decree in storage. Exercise actual gRPC transport.

## B — Durable authorization and ledger (blocking C)

One transactionally consistent store for canonical decree bytes, consumed proposal nonces, reserved/settled spend and receipt state. A unique constraint on nonce consumption, transactionally guarded budget checks and reservation before broadcast. Persist exact integer base units. Refuse startup or execution on missing/corrupt store; no settlement-mode memory fallback. Keep unresolved broadcast reservations until chain reconciliation. Use an exclusive single writer or database transaction isolation; do not merely serialize an in-memory snapshot after broadcasting.

Tests: restart preserves registered decree and nonce; concurrent requests cannot overspend; crash before/after reservation and after ambiguous broadcast; storage error fails closed; expired decree and UTC-day accounting; no duplicate sends on retry. Do not release reservations for uncertain send outcomes. Review day rollover and reservation attribution, plus reverted/hash semantics before enabling settlement.

## C — One seller vertical

Controlled traffic-data seller with CLI initially, Telegram only after proven: JANA compiles W4Roman Decree → JANUS RegisterDecree → HERMES (legacy IMPER) negotiates one HTTP 402 exchange → JANUS VerifyAndSettle → typed Receipt. Keep settlement_enabled=false and allow_mainnet=false by default. The verify-only smoke must assert not_sent, empty hash, zero sent units, and real typed checks. Mock chain and read-only real-chain runs must be labeled separately. A successful verification does not establish payment or seller fulfillment.

A real broadcast is a separate opt-in test, requiring explicit operator approval, an isolated funded throwaway testnet wallet, canonical test USDC, a controlled seller, and independently checked transaction hash and token transfer receipt/logs. No production keys or funds. Publish sanitized receipt evidence with commit, test environment, time, status and hash (if present). Distinguish not_sent, submitted, confirmed and rejected; ambiguous broadcast is not evidence that nothing was sent.

## Policy lab mapping (current Rust source / Protobuf enum)

- Amount zero → AMOUNT_ZERO (amount_positive).
- Over registered budget → AMOUNT_OVER_MAX_PRICE (include previously reserved/spent amount).
- Per-transaction cap → PER_TX_LIMIT.
- UTC-day cap → DAILY_LIMIT.
- Expired decree → DECREE_EXPIRED (decree_not_expired).
- Invalid proposal deadline → DEADLINE_INVALID (deadline_valid).
- Consumed proposal nonce → NONCE_REPLAY (nonce_unused).
- Signature checkbox: REMOVE from the offline lab. Existing AlloySettler checks signer address against payer and returns NotSent with a message on mismatch; there is no corresponding offline typed signature rejection. Test this separately without broadcasting. Authenticated registration is a distinct gate.
- RPC outage → ONCHAIN_RPC_UNAVAILABLE; never infer success.

CI acceptance: run Rust verifier cases and assert specific typed reasons/checks in actual receipts; use a fixed clock and deterministic fixtures. Run scripts/run_all_tests.sh (Python, Go, Rust, stress and local E2E). Publish only fresh successful commit-pinned reports, with skipped cases and environment. The browser simulator is educational only; no simulated PASS can be promoted to evidence. No test may enable settlement or need a real signing key.

## Deferred

Markets, OBS, token tracker, ZK/Venice, P2P discovery, other chains/assets, visual polish. No architecture rewrite. Legacy pages require archival/noindex review; they are not part of the core product.
