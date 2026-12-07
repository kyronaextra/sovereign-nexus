# JANA on Base: release candidate

This is a candidate for a new, separate ERC-20 on Base mainnet (chain ID 8453). It is not a deployment or migration of the Arbitrum Sepolia x402JANA test token, and it does not change the USDC settlement asset or publish a token address.

The contract name is JANA, symbol x402JANA, and precision 18 decimals. It has a fixed supply and no admin mint, pause, owner, or upgrade interface. It mints the full initial supply exactly once to the supplied treasury. The constructor takes the supply in base units, not whole tokens.

## Build and check

From this directory with Node.js and npm:

```bash
npm ci --ignore-scripts
npm test
```

The commands compile with pinned Solidity and OpenZeppelin versions and check the contract interface. They don't contact a wallet or broadcast.

## Mainnet release requirements

1. Confirm the exact token name, symbol, precision, whole-token supply, and public treasury address. Confirm the treasury is controlled by the project. Decide whether fixed supply fits the intended release before finalizing it.
2. Rehearse deployment on Base Sepolia (84532) using disposable accounts. Verify supply, treasury balance, transfers, and source. Test success does not constitute an independent audit.
3. Prepare the exact mainnet arguments and verify chain ID 8453 before the deployer signs. Deployment spends gas and is not reversible. Never share a signing key or seed phrase.
4. Only after the Base transaction confirms and explorer verification matches the artifact, publish the new contract address on the site and in Telegram, clearly labeled Base mainnet. Keep the testnet contract and USDC checkout separate.

References: [Base chain IDs](https://docs.base.org/base-chain/api-reference/ethereum-json-rpc-api/eth_chainId) · [OpenZeppelin ERC-20 fixed supply](https://docs.openzeppelin.com/contracts/5.x/erc20-supply).
