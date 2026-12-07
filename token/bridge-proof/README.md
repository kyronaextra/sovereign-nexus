# JANA Base ↔ TON bridge proof (local, not deployed)

This executable proof models the intended **Base Sepolia ↔ TON Testnet** route, with Base as the sole issuance chain. It is not a smart-contract deployment, testnet transaction, live bridge, receipt indexer, or signer. No chain RPC or network access is used. No custody, supply schedule, payment or Telegram configuration is changed. The fixture signer lives only in memory and models a trusted messaging layer; never run it as an attestation server.

## Run from Git Bash

Requirements: Node.js 20 or later. From the repository root:

```bash
node token/bridge-proof/demo.mjs
node --test token/bridge-proof/bridge.test.mjs
```

The demo shows 100 fixture JANA locked on Base, represented by 100 fixture JANA on TON, then burned on TON for release back on Base. Both inbound and return retries are idempotent. The two wallets, transaction identities and balances are synthetic. The demo does not print explorer hashes.

## Invariants

- New issuance stays on Base; the TON representation is fully backed. No database flags or bot attestations can authorize minting.
- Base circulating + Base locked equals total Base issuance in this model.
- Base locked equals TON outstanding converted to Base units + deposits pending delivery + valid burns pending Base release.
- Fixture precision is 18 decimals on Base and 9 on TON; transfers that cannot be represented exactly are rejected.
- Only finalized source messages for a configured peer, asset and route may execute, once per source identity. Test fixtures also reject invalid signatures and payload modifications.

## Gate for an on-chain proof

1. Confirm **bidirectional Base Sepolia (84532) and TON Testnet** messaging support with official endpoint/peer, verifier, finality and recovery settings. The [Chainlink TON testnet directory](https://docs.chain.link/ccip/directory/testnet/chain/ton-testnet) does not list Base Sepolia among TON outbound lanes; [CCIP on TON is messaging-only](https://docs.chain.link/ccip/v1/ton/api-reference). [LayerZero Base mainnet](https://docs.layerzero.network/v2/deployments/chains/base) and [TON mainnet](https://docs.layerzero.network/v2/deployments/chains/ton) endpoints do not establish a testnet lane. Do not switch to mainnet to work around a missing testnet lane.
2. Use disposable, funded testnet signers. Wire a reviewed test ERC-20 lockbox and a test Jetton master to a verified transport, with authenticated peers and unique message IDs. Keep issuance, bridge mint authorization, receipts, and production access separate. Use the real transport’s documented recovery mechanism for a delayed or failed delivery; never issue tokens from an explorer screenshot.
3. Perform the 100-JANA test round trip. Record source and destination transaction hashes for lock, mint, burn, and release; verify successful execution, authentic contracts and recipients, and identical before/after issuance. Check duplicate, invalid-source, out-of-order and stuck-message handling. No proof of funds movement is claimed until explorer receipts cover both chains.

Current result: local proof passed. No direct public testnet transport was verified, and no funded testnet signers were supplied.
