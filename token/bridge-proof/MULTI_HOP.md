# JANAX402 multi-hop proof

**Base Sepolia → Ethereum Sepolia → TON Testnet**, with the reverse path. This is a local simulation and does not contain a deployable fund-moving adapter. All wallet, transaction and provider fixtures are synthetic. The original direct escrow proof remains in `bridge.mjs`; this additional proof uses the revised, no-pooled-JANA burn/mint model.

## Requirements and trust boundaries

| Component | Responsibility |
| --- | --- |
| Base | Burn the original test token on the source leg; mint on return only after verified authorization, without calling new issuance. |
| Ethereum Sepolia | Authenticate the inbound bridge message and forward the same intent. A relay wallet may pay gas; it never receives JANA or grants mint authority. |
| TON | Mint the mirrored amount only after authenticating the exact forwarded burn; burn the mirror on return. |
| Python Sovereign Orchestrator | Persist stage, stable retry key, and one receipt identity per step. No signing, balances, or permission to mint. |
| Route planner | Compare common-unit fees over allowed directional lanes and fail closed when only disabled, unknown or documented-only lanes exist. No external quotes or automatic execution. |

The proof models authenticated hops with ephemeral fixture keys and explicit simulated finality. Do not reuse them as real oracle or sender credentials. Mint messages bind route version/peers, source burn identity, token, amount, recipient and prior-hop commitment. A real destination receiver must verify the adapter's authenticated peer and replay protection before acting. The local invariant is `Base outstanding + TON outstanding (Base units) + in-flight burns = originally issued Base units`. Bridge minting is replacement supply, not a grant against an annual issuance allocation.

## Run (Git Bash)

Requires Node.js 20+ and Python 3.10+; no dependencies or keys. From the repository root:

```bash
python token/bridge-proof/orchestrated-demo.py
node --test token/bridge-proof/bridge.test.mjs token/bridge-proof/multi-hop.test.mjs
python token/bridge-proof/test_orchestrator.py
```

The Python demo queues each hop and runs it against the Node fixture. It records three synthetic receipt hashes in each direction, restores the original Base balance, and leaves zero TON supply and zero in flight.

## Failure and recovery

There is no cross-chain rollback. A failed delivery leaves an in-flight burn and the same retry identity. The local proof permits a single refund only after a finalized cancellation from the destination, bound to the original transfer. It then rejects a delayed destination mint. For public testnet, implement permanent cancellation and mint as mutually exclusive transitions on the destination contract; return the cancellation via an authenticated path before refunding. If TON cannot confirm the cancellation, keep the transfer pending. A timeout or database flag can never unlock a refund.

## Testnet wiring gate

- [Base Sepolia CCIP directory](https://docs.chain.link/ccip/directory/testnet/chain/ethereum-testnet-sepolia-base-1) lists Ethereum Sepolia as an outbound lane; [Ethereum Sepolia](https://docs.chain.link/ccip/directory/testnet/chain/ethereum-testnet-sepolia) lists Base Sepolia. [Chainlink’s TON tutorials](https://docs.chain.link/ccip/v1/ton/tutorials) document arbitrary messages in both directions between Ethereum Sepolia and TON Testnet; [TON currently supports messages, not native token transfers](https://docs.chain.link/ccip/v1/ton/api-reference). This is a documented candidate topology, not a checked live route for JANA.
- Verify current routers, direction, accepted fee token, verifier/finality policy and both receiver contracts for every leg. Don't assume a triple-verifier setting or infer Hyperlane/LayerZero compatibility from a demo with a different destination. An EVM swap router is not a cross-chain transport.
- Start with one harmless payload in each direction on each leg. Then fund disposable testnet deployment wallets, implement and validate the burn/receiver/cancellation adapters, and record actual explorer receipts for burn, relay and mint in both directions. The proof's synthetic hashes aren't explorer references.
- No production, Telegram, JANUS, USDC, or token supply changes are part of this work.
