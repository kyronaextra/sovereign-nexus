# JANAX402 message-only test and private RPC setup

The local smoke path carries the fixed payload `JANAX402-PING-V1` through Base Sepolia → Ethereum Sepolia → TON Testnet, with Python tracking the synthetic receipts in its SQLite outbox. It has no token operations. Run from the repository root with Python 3.10+ and Node 20+:

```bash
python token/bridge-proof/message_only.py
python token/bridge-proof/test_rpc_message.py
```

## RPC credentials

- In [Alchemy's dashboard](https://www.alchemy.com/docs/create-an-api-key), create an app scoped to Base Sepolia and Ethereum Sepolia. Use the HTTPS URL for each network.
- Create a testnet key through the [official TON Center key route](https://docs.ton.org/get-support). The preflight sends it in `X-API-Key` only to `testnet.toncenter.com` and follows no redirects.
- Set `JANA_BASE_SEPOLIA_RPC_URL`, `JANA_ETH_SEPOLIA_RPC_URL`, and `JANA_TON_TESTNET_API_KEY` in the bridge runner only. Optional: `JANA_TON_TESTNET_RPC_URL` overrides the testnet masterchain info URL. Do not add them to the Telegram webhook, public site, repository, or chat.

```bash
python token/bridge-proof/preflight_testnets.py --require-private
```

The preflight verifies both EVM chain IDs before querying `eth_blockNumber`, and verifies the TON global ID and last masterchain height. It prints neither credential URLs nor keys. These are read requests, not a bridge delivery check. The public requests from the cloud runner had HTTP 403 responses with Cloudflare headers; that does not show that a user's private keys are invalid or that their VPS is blocked.

## On-chain test gate

- `contracts/JanaMessageProbe.sol` is a compiled, Base-Sepolia-only source event fixture. Call `emitProbe` only with zero value and a unique nonce. It cannot mint or burn. It emits the source event; it does **not** send a CCIP message.
- Wire a test receiver on Ethereum Sepolia and a message-only test receiver on TON Testnet to the authenticated transport. Use the [CCIP TON tutorials](https://docs.chain.link/ccip/v1/ton/tutorials) for the documented test lane. The final receiver must check the bound origin, peer and probe ID and have no Jetton mint authority for this stage.
- With disposable signed wallets and test gas, run the message-only hop and verify finalized receipts for the Base source event, Ethereum relay and TON acknowledgement. “Zero value” still costs testnet gas. If credentials, receivers, or explorer evidence are missing, stop. Do not issue or confirm a mint request just to prove transport.
- Burn-and-mint remains a separated follow-up after the message-only test, with explicit operator approval. API access credentials are never signing keys.
