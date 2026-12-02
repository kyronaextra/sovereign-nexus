# JANUS operations (round 3)

Nothing here is automated beyond what is stated. Settlement stays `settlement_enabled = false`
until the owner explicitly turns it on for a supervised testnet send.

## Part lifecycle

`reserved` → `submitted` (signed bytes stored as `raw_tx`) → `confirmed` (receipt `confirmations`
blocks deep, block stored) or `reverted` (revert receipt at depth; spend released, hash kept).

* A shallow receipt changes nothing; part 2 is refused until part 1 is confirmed **at depth**.
* Reorg window: every sweep re-reads confirmed parts mined within `reorg_window_blocks` of the
  tip. If the quorum no longer shows the same success in the same block, the part goes back to
  `submitted` (spend still counted) and is resolved again. An RPC outage is not treated as a reorg.
* No receipt: the reconciler re-broadcasts the **same stored bytes** (never re-signs) at most once
  per `rebroadcast_interval_secs`. The part is released only when provably dead: past deadline +
  `reconcile_grace_secs` AND the payer's mined nonce is past the pinned nonce.

## Seeing stuck or legacy parts

```sh
janus-vault ledger-report --db data/janus-ledger.sqlite     # read-only JSON, never writes
```

`legacy: true` rows (created before rounds 2/3) have no payer, pinned nonce or raw tx: the
reconciler can never prove them dead or re-broadcast them. They hold their spend until an operator
resolves them by hand.

## Stuck transaction: manual cancel procedure (no subcommand, by design)

Use only when a part has been `submitted` for a long time, re-broadcast has not helped (for example
its fee is below the current base fee), and the owner has approved the action.

1. Stop JANUS (so nothing else signs with the payer key).
2. `ledger-report`: note the part's `payer`, `tx_nonce` and `tx_hash`. Check on a block explorer
   that the payer's mined nonce is still `tx_nonce` (otherwise the tx, or something else, already
   used it: do nothing and let the reconciler resolve it).
3. Sign and send, with the payer key, a **cancel**: a 0-value ETH transfer from the payer **to
   itself**, nonce = `tx_nonce`, on chain 421614, with a max fee above the original (and within
   what the owner approved). Do **not** send a replacement USDC transfer.
4. Restart JANUS. Once the cancel is mined and the deadline + grace has passed, the reconciler sees
   the original hash missing and the nonce consumed, and releases the part. A retry then pays again.

Why a 0-value self-send and never a "replacement transfer": the reconciler only knows the original
hash. If a replacement USDC transfer mined at that nonce, the original would look dead, the part
would be released, and a retry would **pay the merchant twice**. A 0-value self-send moves no USDC,
so the release is correct. Either the original or the cancel mines, never both (same nonce).

Risks: the cancel can lose the race (the original mines first; then the cancel is simply never
mined and the part confirms normally); it costs gas; it needs the signer key outside JANUS, so do it
only on a trusted machine and never paste the key anywhere.

## Transport (TLS / mTLS)

| Hop | Config |
|---|---|
| JANUS listener | `tls_cert_path` + `tls_key_path` (TLS); add `tls_client_ca_path` to REQUIRE client certs. Plaintext on a non-loopback address is refused unless `allow_insecure_listen = true` / `JANUS_ALLOW_INSECURE_LISTEN=true`. |
| IMPER → JANUS | `hermes.json` `tls.ca_cert_path` (+ `client_cert_path`/`client_key_path`). Plaintext only to loopback unless `HERMES_ALLOW_INSECURE=true`. |
| IMPER listener | `tls.server_cert_path` + `server_key_path`; add `tls.client_ca_path` to require client certs. |
| JANA → JANUS / IMPER | `NEXUS_CA_CERT` (+ `NEXUS_CLIENT_CERT`/`NEXUS_CLIENT_KEY`). Plaintext only to loopback unless `NEXUS_ALLOW_INSECURE=true`. |

docker-compose uses the plaintext opt-ins on its private network (host ports are loopback-bound).

## Optional IMPER reported state

`hermes.json` `rpc_url_env` names an env var with a read-only RPC URL. IMPER then reads chain id,
payer USDC balance and pending nonce **for every part** and sends them as `ReportedChainState`.
JANUS still reads the chain itself and rejects any disagreement. IMPER can only call
`eth_chainId`, `eth_call` and `eth_getTransactionCount`; the URL is never logged.

## Supervised testnet send: checklist (owner's go required)

Nothing below is run by any script in this repo. Each step is done by the owner, or with her
explicit go, on Arbitrum Sepolia (421614) only.

1. Wallets. On her own machine, create a fresh throwaway TESTNET key (the payer). Never paste it
   into chat, code, git or a ticket. Pick a second address she controls as the merchant (a plain
   EOA, not a contract).
2. Fund the payer on Arbitrum Sepolia: a little ETH for gas (JANUS requires at least
   `min_gas_wei` = 0.00001 ETH; two transfers cost far less than 0.001 ETH) and test USDC from
   Circle's faucet (the demo price is 0.08 USDC = part 1 0.008 + part 2 0.072).
3. `.env` (never committed): `ARB_SEPOLIA_RPC_URL`, `JANUS_SIGNER_PRIVATE_KEY` (the payer key),
   `JANA_PAYER_ADDRESS` (its address), `USDC_CONTRACT_ADDRESS` (Circle's Sepolia USDC),
   `MOCK_SELLER_PAY_TO` (the merchant address). Use a fresh `JANUS_DB_PATH`.
4. Read-only first: `janus-vault probe` (chain 421614, USDC code present, decimals 6, tip) and the
   three stress scripts with the RPC set. All must pass.
5. With her go: start JANUS with `JANUS_SETTLEMENT_ENABLED=true` and NO `JANUS_MOCK_CHAIN`, then
   the mock seller, IMPER, and one JANA query (e.g. "buy traffic data under 0.10 USDC").
6. Expect part 1 `submitted` → `confirmed` (3 blocks deep), then part 2, then status `confirmed`
   with both hashes. Check both on an Arbitrum Sepolia explorer.
7. Afterwards: stop JANUS, set settlement back to false, and run `janus-vault ledger-report`
   (expect no `submitted`/`reserved` rows).

## Token allowlist (testnet)
The default allowlist is **Circle USDC** and the **x402JANA** test token on Arbitrum Sepolia
(`0x75faf114eafb1BDbe2F0316DF893fd58CE46AA4d` and `0x4D9b4ea6B9B2E629617dd3309FA90aaC6368c6Bc`).
There is no mainnet x402JANA entry (mainnet USDC is listed but inert unless `allow_mainnet` is on).
Pick the token in JANA with `JANA_TOKEN_SYMBOL=x402JANA` (or leave the default path on USDC via
`USDC_CONTRACT_ADDRESS`). The payer must hold that token, and the seller must quote it as its `asset`.

EIP-712 domains (for EIP-3009 `transferWithAuthorization`; settlement today still signs an ERC-20
`transfer`): USDC is name `"USD Coin"` version `"2"`; x402JANA is name `"x402JANA"` version `"1"`.
`janus-vault probe` re-checks each token's code, decimals and on-chain `DOMAIN_SEPARATOR` against
those values. A swapped domain is refused at startup.

To add another token (testnet only):
1. JANUS: add it as `[[allowed_tokens]]` in `janus.toml`, **and re-list USDC and x402JANA** (a list
   REPLACES the default). Set `eip712_name` and `eip712_version` to the contract's EIP-712 domain.
   Restart JANUS. A bad entry stops it at startup.
2. IMPER: set `allowed_tokens` in `hermes.json` to the same list (early filter; JANUS stays the authority).
3. JANA: write the same list to a JSON file and set `JANA_TOKENS_FILE` (plus `JANA_TOKEN_SYMBOL` to pick it).
4. Check read-only: `janus-vault probe` reports code, decimals and EIP-712 domain match for every listed token.
Limits: `max_per_tx_units` and `max_daily_units` are 6-decimal base units shared by every token (the
daily ledger is not per token), which is why only 6-decimal tokens are accepted. Remove the entry and
restart to revoke a token; nothing else changes.
