# JANA on Base: release candidate

This is a candidate for a new, separate ERC-20 on Base mainnet (chain ID 8453). It is not a deployment or migration of the Arbitrum Sepolia x402JANA test token, and it does not change the USDC settlement asset or publish a token address.

The contract name is JANA, symbol x402JANA, and precision 18 decimals. The contract enforces an unchangeable **1,000,000 JANA cap** (10^24 base units). The cap is not the initial supply. At deployment, a separate initial mint amount goes to the public treasury. Only wallets assigned `MINTER_ROLE` can mint more, and minting cannot exceed the cap. The admin can grant or revoke that role; the admin cannot mint without the role. There is no cap setter, pause, burn, or upgrade interface. The constructor is `JANA(treasury, initialSupplyUnits, admin, minter)`. Amounts are in base units, not whole tokens.

## Build and check

From this directory with Node.js and npm:

```bash
npm ci --ignore-scripts
npm test
```

The commands compile with pinned Solidity and OpenZeppelin versions and check the contract interface. They don't contact a wallet or broadcast. To validate the implementation against a local in-memory EVM, install `web3` and `eth-tester[py-evm]` in a disposable Python virtual environment, then run `python test-local.py` after compiling. The tests use generated local accounts only.

## Mainnet release requirements

1. Confirm the launch mint (0 to 1,000,000 whole JANA) and the public treasury, admin, and initial minter addresses. Confirm the project controls these addresses and can revoke or rotate the minting role.
2. Rehearse deployment on Base Sepolia (84532) using disposable accounts. Verify the 1,000,000 cap, initial supply, treasury balance, minter authorization, transfers, and source. Test success does not constitute an independent audit.
3. Prepare the exact mainnet arguments and verify chain ID 8453 before the deployer signs. Deployment spends gas and is not reversible. Never share a signing key or seed phrase.
4. Only after the Base transaction confirms and explorer verification matches the artifact, publish the new contract address on the site and in Telegram, clearly labeled Base mainnet. Keep the testnet contract and USDC checkout separate.

References: [Base chain IDs](https://docs.base.org/base-chain/api-reference/ethereum-json-rpc-api/eth_chainId) · [OpenZeppelin ERC-20 cap](https://docs.openzeppelin.com/contracts/5.x/api/token/erc20#ERC20Capped) · [OpenZeppelin role-based access control](https://docs.openzeppelin.com/contracts/5.x/access-control).
