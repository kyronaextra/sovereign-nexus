# JANA test token

JANA is the test coin for Sovereign Nexus. This folder is a Foundry project that builds a plain ERC-20 named **JANA** (symbol **JANA**) on **Arbitrum Sepolia only** (chain id `421614`). It is not for mainnet, and it is not a substitute for USDC.

The token uses **6 decimals**, the same as USDC, so amounts in JANUS can stay in the same base units. The owner can mint, but only up to a fixed max supply (default: 1,000,000,000 JANA). There is no tax, no extra transfer logic, and the contract is not upgradeable.

This package does **not** change JANUS. After a deploy, JANUS will still only accept Circle's USDC until someone later adds an allowlist (see the last section).

## What you need before a deploy

A funded throwaway wallet on Arbitrum Sepolia, plus two environment variables. Put them in the private secrets file on the box (`/home/box/secrets/sovereign-nexus.env`), never in this repo, never in chat:

- `JANUS_SIGNER_PRIVATE_KEY` — the throwaway testnet private key (the same name JANUS already uses).
- `ARB_SEPOLIA_RPC_URL` — an HTTPS Arbitrum Sepolia RPC (for example the Alchemy JANAX402 endpoint).

Optional:

- `JANA_MAX_SUPPLY` — max supply in base units (6 decimals). Default is `1000000000000000` (1 billion JANA).
- `JANA_INITIAL_MINT` — how many base units to mint to the deployer. Default is the full max supply.
- `ARBISCAN_API_KEY` — only needed if you want to verify the source on Arbiscan Sepolia.

The deploy script **refuses any chain id other than 421614**. Ethereum mainnet (`1`) and Arbitrum One (`42161`) will revert with `WrongChain`.

## Build and test

From this folder, with Foundry on your `PATH`:

```bash
forge test -vv
```

Tests generate fresh wallets at runtime. They do not use live keys or a live RPC.

## How to deploy (only after the wallet has test ETH)

Check that you are really talking to Arbitrum Sepolia, and that the wallet has gas. Do not print the private key or the RPC URL.

```bash
set -a
source /home/box/secrets/sovereign-nexus.env
set +a

# Confirm chain id is 421614 (do not print the RPC URL).
cast chain-id --rpc-url "$ARB_SEPOLIA_RPC_URL"

# Public address only:
DEPLOYER=$(cast wallet address --private-key "$JANUS_SIGNER_PRIVATE_KEY")
echo "$DEPLOYER"
cast balance "$DEPLOYER" --rpc-url "$ARB_SEPOLIA_RPC_URL" --ether
```

If the balance is zero, stop and fund that address from an Arbitrum Sepolia faucet (Alchemy, Circle, or the official Arbitrum faucet). Then come back.

When it has gas, from this folder:

```bash
forge script script/Deploy.s.sol:Deploy \
  --rpc-url "$ARB_SEPOLIA_RPC_URL" \
  --broadcast \
  --chain-id 421614
```

The script reads `JANUS_SIGNER_PRIVATE_KEY` and `ARB_SEPOLIA_RPC_URL` itself and will not start if either is missing. It also re-checks the chain id and will not broadcast on any other network.

After it succeeds, write down:

- the JANA contract address (printed as `JANA deployed at`)
- the deploy transaction hash (also in `broadcast/Deploy.s.sol/421614/run-latest.json`)

Confirm the contract actually has code:

```bash
cast code "$JANA_ADDRESS" --rpc-url "$ARB_SEPOLIA_RPC_URL"
```

That should be a long hex bytecode string, not `0x`.

## How to verify on Arbiscan Sepolia

You need an Arbiscan API key in `ARBISCAN_API_KEY`. Constructor arguments are the max supply and the initial mint, both as uint256 base units. With the defaults (1 billion JANA, full initial mint):

```bash
forge verify-contract "$JANA_ADDRESS" src/JANA.sol:JANA \
  --chain-id 421614 \
  --etherscan-api-key "$ARBISCAN_API_KEY" \
  --constructor-args $(cast abi-encode "constructor(uint256,uint256)" 1000000000000000 1000000000000000) \
  --watch
```

The explorer page is `https://sepolia.arbiscan.io/address/<JANA_ADDRESS>`.

## What JANUS would need to accept JANA (not implemented here)

JANUS today pins Circle's Arbitrum Sepolia USDC at `0x75faf114eafb1BDbe2F0316DF893fd58CE46AA4d`. That address is hard-coded in `janus-vault/src/symmetry.rs` (`canonical_usdc`, `USDC_ARBITRUM_SEPOLIA`) and checked again when a decree is registered in `vault.rs`. Config comments in `janus.toml` say the USDC contract is not configurable. None of that is changed by this token package.

To accept JANA as an allowlisted asset **alongside** USDC (not instead of it), JANUS would need roughly:

1. **Config fields.** A per-chain allowlist of extra token addresses, for example `allowed_tokens` or a dedicated `jana_token` address in `janus.toml` (and a matching env or documented value in `.env.example`). The Circle USDC pin should stay. Mainnet should stay off unless `allow_mainnet` is explicitly turned on, and a JANA mainnet address should not be added casually.
2. **The code-present check.** Symmetry already requires `chain.code_len(token) > 0` and rejects with `OnchainTokenNoCode`. That same check should run against the JANA address after deploy (`cast code` must be non-empty). What has to change is the *address* being checked: `token_is_canonical_usdc` / `TokenNotCanonicalUsdc` would need to mean "USDC or an allowlisted token such as JANA," not "USDC only."
3. **Decimals.** JANUS already calls `decimals()` on chain and requires `decimals() == 6` (`USDC_DECIMALS`). JANA uses 6 decimals so that check can stay. JANUS should keep reading `decimals()` from the chain and must not trust a config-only value.

Settlement already transfers `v.token()`, so once verification accepts a JANA address the transfer call would go to JANA. Labels such as `payer_usdc_units` and `OnchainInsufficientUsdc` are still USDC-named and would need a careful pass so a JANA payment is checked against the JANA balance, not assumed to be USDC.

Do not implement any of the above in this change. Deploying JANA on testnet does not, by itself, make JANUS take it as payment.
