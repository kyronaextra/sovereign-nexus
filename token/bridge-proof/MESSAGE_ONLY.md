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

## Bridge runner rollout

Run the existing preflight on the **same private host or container** that will send the test message. A Git Bash session on your PC does not set variables inside a VPS or container. Clone the repo on the runner with read-only GitHub access, or update an existing checkout. Run these commands from its repo root:

```bash
git fetch origin janax402/base-ton-proof
# First checkout only; on later runs use: git switch janax402/base-ton-proof
git switch -c janax402/base-ton-proof FETCH_HEAD

# For a one-off run in Bash, input credentials without echoing them.
read -r -s -p 'Base Sepolia HTTPS URL: ' JANA_BASE_SEPOLIA_RPC_URL; echo
read -r -s -p 'Ethereum Sepolia HTTPS URL: ' JANA_ETH_SEPOLIA_RPC_URL; echo
read -r -s -p 'TON Center testnet API key: ' JANA_TON_TESTNET_API_KEY; echo
export JANA_BASE_SEPOLIA_RPC_URL JANA_ETH_SEPOLIA_RPC_URL JANA_TON_TESTNET_API_KEY
python token/bridge-proof/preflight_testnets.py --require-private
```

For a service, inject those names through the runner's secret configuration instead. A file named `.env` is not automatically loaded by this Python script. The alternate variable names in the supplied drafts are not supported. The preflight needs no `pip` dependencies and reports chain identity, height and sanitized failures. `private_config_missing` means no private request was sent; a 403 does not establish the cause by itself.

## What counts as live proof

1. Stop unless the runner's preflight reports `ok: true` for all three expected network IDs: `84532`, `11155111`, and `-3`.
2. Verify the sender and authenticated receiver addresses for both hops on their respective testnets. A public setter or a sample contract that just stores a string is not a bridge receiver. The proposed `POST /ton/send-message` is not part of this PR and cannot substitute for a verified relay.
3. Fund disposable test wallets only, based on the deployed route's estimated gas and transport fees. Do not pass signing keys to the preflight, use mainnet wallets, or enable any token permissions.
4. Send one unique probe and record the actual Base transaction hash and matching event log index, Ethereum transaction hash and matching relay event, and TON transaction hash and authenticated acknowledgement. Match the probe ID and payload across all three; independently verify finality, expected contracts and origin. Placeholder hashes, an HTTP 200, or three unrelated transactions are not proof.
5. Record the public testnet evidence in PR #14 only after verification. Never post RPC URLs containing keys, API keys, private keys, or seed phrases.

Current gate: no dedicated runner or private RPC credentials verified, no authenticated receivers deployed for this proof, and no public three-hop receipts. Local fixtures remain local.
