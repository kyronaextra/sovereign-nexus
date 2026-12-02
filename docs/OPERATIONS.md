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
