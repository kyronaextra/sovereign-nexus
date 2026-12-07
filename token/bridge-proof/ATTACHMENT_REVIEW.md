# Attachment review: JANA multi-hop, referrals and reserve

Source material reviewed: two flow-diagram screenshots, `Problem.md`, the PDF on JANA logic modules, and the Python supply-audit draft. These are design inputs, not deployment evidence. This review supersedes the inaccurate transport labels in the screenshots. The original files and sample secrets are not needed in source control.

## Corrected bridge flow

```mermaid
flowchart LR
  B[Base Sepolia: finalized JANA burn] -->|Authenticated message only| E[Ethereum Sepolia: verify and forward]
  E -->|Authenticated message only| T[TON Testnet: mint once to bound recipient]
  O[Python: receipt journal and retry outbox] -. observes .-> B
  O -. observes .-> E
  O -. observes .-> T
```

The return path reverses the roles: TON burn → Ethereum relay → Base replacement mint. Ethereum holds no JANA. The orchestrator records evidence and queues a retry; it never supplies mint authority. If Go submits or relays a transaction, the receiver must still verify authenticated transport, approved origin/peer, asset, transfer ID, amount, recipient, and replay state.

| Draft detail | Repository decision |
| --- | --- |
| `mainnet.base.org` labeled Base Sepolia | Reject mainnet in testnet runtime configuration. Require `eth_chainId = 84532` on Base Sepolia, `11155111` on Ethereum Sepolia, and the TON testnet domain. Do not trust an RPC hostname as proof of network. |
| CCTP burn creates JANA bridge rights | A new JANA is not shown as a configured Circle asset. Native USDC CCTP is not a JANA burn verifier. Keep JANA issuance and USDC payments separate. |
| No CCIP path from Ethereum Sepolia to TON Testnet | Chainlink documents a **message-only** route, not native token transfer. The JANA adapters and public round trip remain unverified. |
| `GET /check-pivot` triggers mint | Status reads have no side effects. Queued work uses the original immutable transfer ID. Do not expose general-purpose mint or reserve-unlock routes. |
| Gateway HTTP 200 means `MINTED_TON` | Confirm successful execution and the expected Jetton master, recipient, amount, and finalized receipt. Provider submission is not settlement. |
| Timeout triggers rollback | Keep pending and retry with the same identity. Refund only after an authenticated, finalized terminal cancellation that makes a late destination mint impossible. |

## Referral and reserve notes

- Treat the PDF's 500-JANA bounty as a proposal, not live configuration. Before any payout, finalize whether it is awarded once per referred user or per eligible purchase. Use an authenticated buyer identity, unique verified purchase ID, and an atomic reward/outbox write. Confirm a payout only from its verified chain event; do not update spendable balances from a referral API call.
- The PDF's 2M reserve conflicts with the earlier 1M allocation, and a 10M launch mint conflicts with a 1M annual cap if launch issuance counts. This PR does not change the supply policy or allocate tokens. Any reserve lock and release must be enforced by an on-chain contract, with an explicit authority or verifiable predicate. A database mirrors it; it does not release funds.
- PostgreSQL port 5432 is not an HTTP API. A future service needs a database driver or an authenticated ledger service. Store on-chain amounts in integer base units and deduplicate events by network plus transaction identity and event index, not hash alone.

## Supply audit

The Python PDF compares cumulative Base burns with TON circulation after subtracting a reserve. That misses burns in the return direction, pending messages and refunds, and its division introduces floating point. The proof uses exact integer base units: `Base outstanding + TON outstanding converted to Base units + unreconciled burns = Base issuance` under the fixture's one-time issuance assumptions. A locked reserve still belongs to outstanding supply. The report validator reconciles every checkpoint and rejects mismatches or floats. This is not a production burn indexer or attestation verifier.

## Read-only public testnet preflight

```bash
python token/bridge-proof/preflight_testnets.py
```

This checks EVM chain IDs and the TON masterchain global ID. It does not deploy receivers, verify lane health or send messages. Failed or mismatched endpoint responses are not accepted.

## Export the local audit

```bash
python token/bridge-proof/orchestrated-demo.py --audit-out jana-bridge-audit.json
python token/bridge-proof/audit_supply.py jana-bridge-audit.json
python token/bridge-proof/test_audit_export.py
```

The export labels every event synthetic and includes both journeys and final balances. It never contains signing keys and refuses to overwrite an existing file. It is not an explorer receipt or evidence of a live bridge.

References: [Base chain IDs](https://docs.base.org/base-chain/api-reference/ethereum-json-rpc-api/eth_chainId) · [Circle CCTP scope](https://developers.circle.com/cctp) · [CCIP TON tutorials](https://docs.chain.link/ccip/v1/ton/tutorials).
