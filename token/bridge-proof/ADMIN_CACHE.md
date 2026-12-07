# Owner-only finalized balance cache resync

`jana-brain/src/sovereign_admin.py` provides an unmounted FastAPI app factory for a private testnet admin service. It does not change balances on-chain. It has no signing key, transfer, burn, mint, reserve release, or order-fulfillment controls.

## Contract

```http
POST /Sovereign_Admin_Override
Authorization: Bearer <owner credential>
Content-Type: application/json

{"request_id":"550e8400-e29b-41d4-a716-446655440000","subject":"member-1","reason":"reconcile after confirmed TON receipt"}
```

- Accept a subject bound to an existing server-side wallet. Chain, token, wallet and the read-only adapter are server configuration. Never accept an amount or height from the caller.
- Keep the admin listener private and use HTTPS for any proxied traffic. Store the separate owner credential in a secret manager; do not reuse a Telegram or RPC key.
- The trusted adapter must obtain the finalized balance. For TON, resolve the linked owner's wallet for the configured Jetton master and validate its owner/master and the finalized masterchain reference. An unconfirmed indexer balance, an HTTP success, a wallet-provided amount, or transfer delta is not enough. No production adapter is provided with this draft.
- Persist exact integer base units as text in SQLite. The cache and before/after audit record share one transaction. Reject finalized-height regression and conflicting results at the same block. Repeat a request ID to recover a prior response; it cannot be reused for a different subject or reason.
- Return `onchain_write: false`. Never use this display cache as authorization to spend, issue, qualify rewards, or release a reserve.

## Local test

Run from the repo root with FastAPI and HTTPX installed in a test virtual environment:

```bash
python token/bridge-proof/test_admin_override.py
```

Tests use a synthetic finalized-balance adapter. No admin service is deployed and no account balances are read.
