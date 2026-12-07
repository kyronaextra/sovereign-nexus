// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

import {Script, console} from "forge-std/Script.sol";
import {JANA} from "../src/JANA.sol";

/// @title Deploy JANA
/// @notice Broadcasts only on Arbitrum Sepolia (chain id 421614). Refuses every other chain,
///         including Ethereum mainnet and Arbitrum One. The signer key and RPC URL are read
///         from the environment and are never hard-coded.
///
/// Env (required):
///   JANUS_SIGNER_PRIVATE_KEY  throwaway testnet key of the deployer
///   ARB_SEPOLIA_RPC_URL       Arbitrum Sepolia HTTPS RPC
///
/// Env (optional):
///   JANA_MAX_SUPPLY           base units; default 1_000_000_000 * 10^6 (1 billion JANA)
///   JANA_INITIAL_MINT         base units minted to the deployer; default = max supply
contract Deploy is Script {
    uint256 public constant ARBITRUM_SEPOLIA_CHAIN_ID = 421614;
    /// @dev 1,000,000,000 JANA, 6 decimals.
    uint256 public constant DEFAULT_MAX_SUPPLY = 1_000_000_000 * 1e6;

    error WrongChain(uint256 got);
    error MissingSignerKey();
    error MissingRpcUrl();

    /// @notice Reverts unless the connected chain is Arbitrum Sepolia.
    function requireArbitrumSepolia() public view {
        if (block.chainid != ARBITRUM_SEPOLIA_CHAIN_ID) {
            revert WrongChain(block.chainid);
        }
    }

    /// @dev Reads required env vars. Never logs them. The RPC connection itself is still
    ///      the one passed to `forge script --rpc-url $ARB_SEPOLIA_RPC_URL`.
    function readRequiredEnv() public view returns (uint256 pk, string memory rpc) {
        pk = vm.envUint("JANUS_SIGNER_PRIVATE_KEY");
        if (pk == 0) revert MissingSignerKey();
        rpc = vm.envString("ARB_SEPOLIA_RPC_URL");
        if (bytes(rpc).length == 0) revert MissingRpcUrl();
    }

    /// @notice Deploy with an explicit key and supply. Still refuses any non-Sepolia chain.
    ///         Used by tests so they do not have to share process-global env vars.
    function deployWithConfig(uint256 pk, uint256 maxSupply, uint256 initialMint) public returns (JANA token) {
        requireArbitrumSepolia();
        if (pk == 0) revert MissingSignerKey();
        vm.startBroadcast(pk);
        token = new JANA(maxSupply, initialMint);
        vm.stopBroadcast();
    }

    function run() external returns (JANA token) {
        requireArbitrumSepolia();
        (uint256 pk,) = readRequiredEnv();

        uint256 maxSupply = vm.envOr("JANA_MAX_SUPPLY", DEFAULT_MAX_SUPPLY);
        uint256 initialMint = vm.envOr("JANA_INITIAL_MINT", maxSupply);

        token = deployWithConfig(pk, maxSupply, initialMint);

        console.log("JANA deployed at", address(token));
        console.log("chain id", block.chainid);
        console.log("maxSupply", maxSupply);
        console.log("initialMint", initialMint);
        console.log("owner", token.owner());
    }
}
