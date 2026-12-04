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
| IMPER listener | `tls.server_cert_path` + `server_key_path`; add `tls.client_ca_path` to require client certs. Default `listen_addr` is `127.0.0.1:57051`. Plaintext on a non-loopback address is refused at startup unless TLS is configured or `HERMES_ALLOW_INSECURE=true` (same rule as JANUS). |
| JANA → JANUS / IMPER | `NEXUS_CA_CERT` (+ `NEXUS_CLIENT_CERT`/`NEXUS_CLIENT_KEY`). Plaintext only to loopback unless `NEXUS_ALLOW_INSECURE=true`. |

docker-compose uses the plaintext opt-ins on its private network (host ports are loopback-bound).

Default ports: IMPER `127.0.0.1:57051`, JANUS `127.0.0.1:57052` (moved off 50051/50052, which the sandbox platform uses on this box).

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
4. Read-only first: `janus-vault probe` (chain 421614, USDC/x402JANA/WETH code present, decimals
   6 or 18 as listed, tip) and the
   three stress scripts with the RPC set. All must pass.
5. With her go: start JANUS with `JANUS_SETTLEMENT_ENABLED=true` and NO `JANUS_MOCK_CHAIN`, then
   the mock seller, IMPER, and one JANA query (e.g. "buy traffic data under 0.10 USDC").
6. Expect part 1 `submitted` → `confirmed` (3 blocks deep), then part 2, then status `confirmed`
   with both hashes. Check both on an Arbitrum Sepolia explorer.
7. Afterwards: stop JANUS, set settlement back to false, and run `janus-vault ledger-report`
   (expect no `submitted`/`reserved` rows).

## Token allowlist (testnet)
The default allowlist is **Circle USDC**, the **x402JANA** test token, and official **WETH** on
Arbitrum Sepolia (`0x75faf114eafb1BDbe2F0316DF893fd58CE46AA4d`,
`0x4D9b4ea6B9B2E629617dd3309FA90aaC6368c6Bc`, `0x980B62Da83eFf3D4576C647993b0c1D7faf17c73`).
There is no mainnet x402JANA entry. Mainnet USDC and official Arbitrum One WETH
(`0x82aF49447D8a07e3bd95BD0d56f35241523fBab1`) are listed but inert unless `allow_mainnet` is on.
Pick the token in JANA with `JANA_TOKEN_SYMBOL=x402JANA` or `WETH` (or leave the default path on
USDC via `USDC_CONTRACT_ADDRESS`). The payer must hold that token, and the seller must quote it as
its `asset`. Amounts are exact integer base units of that token (wei for WETH). Trailing zeros may
be stripped for *display* only; the real path never trims 18 decimals to 6 (see
`docs/TRIM18-EXPERIMENT.md`).

Settlement is a payer-signed ERC-20 `transfer` for every token. WETH has no EIP-3009:
`eip3009 = false`, the EIP-3009 helper refuses it, and `janus-vault probe` skips
`DOMAIN_SEPARATOR` for that token. Any future x402-exact 3009 path must fail closed for a non-3009
token rather than reuse another token's domain.

EIP-712 domains (optional 3009 helper only): USDC is name `"USD Coin"` version `"2"`; x402JANA is
name `"x402JANA"` version `"1"`. `janus-vault probe` re-checks each EIP-3009 token's code, decimals
and on-chain `DOMAIN_SEPARATOR` against those values. A swapped domain is refused at startup.

Wire amounts stay `uint64` (max ≈ 18.45 ETH at 18 decimals). The ledger stores amounts as SQLite
INTEGER (`i64`, max ≈ 9.22 ETH). Official WETH caps are 1 ETH/tx and 5 ETH/day, both within `i64`.
Caps are per token, in that token's base units. A non-6-dec token must set them explicitly.

**Ledger upgrade:** daily spend moves to `daily_spend_token (day, token, units)`. The older
`daily_spend` table is left unused (it mixed every token's units). Opening an older file therefore
resets the daily counter once; in-flight parts still release correctly (legacy rows with an empty
token column do not decrement the new table).

To add another token (testnet only):
1. JANUS: add it as `[[allowed_tokens]]` in `janus.toml`, **and re-list the defaults you want to
   keep** (a list REPLACES the default). For an EIP-3009 token set `eip712_name` and
   `eip712_version`. For a non-3009 token set `eip3009 = false`. A non-6-dec token must also set
   `max_per_tx_units` and `max_daily_units` in its base units (≤ `i64::MAX`). Restart JANUS. A bad
   entry stops it at startup.
2. IMPER: set `allowed_tokens` in `hermes.json` to the same list (early filter; JANUS stays the authority).
3. JANA: write the same list to a JSON file and set `JANA_TOKENS_FILE` (plus `JANA_TOKEN_SYMBOL` to pick it).
4. Check read-only: `janus-vault probe` reports code and decimals for every listed token, and an
   EIP-712 domain match for every EIP-3009 token.
Remove the entry and restart to revoke a token; nothing else changes.

## Python lockfiles (hashed)
`jana-brain/requirements.txt`, `jana-brain/requirements-telegram.txt` and `packaging/windows/requirements-windows.txt` are
generated, fully pinned lockfiles with sha256 hashes (every transitive dependency). Install them with `--require-hashes`
(the Dockerfile and `setup.ps1` already do), so a tampered or unexpected package file is refused. Edit the matching
`*.in` input, then regenerate (uv; `--universal` makes one lock that works on Linux, macOS and Windows):

    cd jana-brain
    uv pip compile requirements.in --universal --python-version 3.11 --generate-hashes -o requirements.txt
    uv pip compile requirements-telegram.in --universal --python-version 3.11 --generate-hashes -c requirements.txt -o requirements-telegram.txt
    cd ../packaging/windows
    uv pip compile requirements-windows.in --universal --python-version 3.11 --generate-hashes -o requirements-windows.txt

`cryptography` is test-only (Sovereign Cloak cross-checks): it lives in `requirements-telegram.in`/`.txt` (the dev/test lock), not in
`requirements.txt`, which is what the production JANA image installs.

Review the diff, run `pip-audit -r jana-brain/requirements-telegram.txt`, and run the tests before committing.

## Docker: ledger volume and non-root user
JANUS runs as uid/gid 10001 and keeps its ledger in the named volume `janus-ledger` mounted at `/app/data`
(default `JANUS_DB_PATH=/app/data/janus-ledger.sqlite`). Docker copies the image directory's owner into a **new, empty**
volume only. A `janus-ledger` volume created earlier by a root-owned image is **not re-chowned**, and JANUS will then fail
closed (it cannot create or open the ledger). Fix it once, with the stack stopped and after taking a backup:

    docker compose run --rm --no-deps --user 0 --entrypoint chown janus -R 10001:10001 /app/data

(or remove the old volume if it holds nothing you need: `docker volume rm <project>_janus-ledger`). The JANUS ledger code also
forces 0600 on the db and its `-wal`/`-shm` files and 0700 on any directory it creates.
The images are built with the repo root as context; `.dockerignore` keeps `.git`, `target`, venvs, ledgers, `.env*`, keys and backups out.
