// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

import {ERC20} from "@openzeppelin/contracts/token/ERC20/ERC20.sol";
import {Ownable} from "@openzeppelin/contracts/access/Ownable.sol";

/// @title JANA
/// @notice Test token for Sovereign Nexus on Arbitrum Sepolia (chain id 421614).
/// @dev Standard OpenZeppelin ERC-20. Name and symbol are "JANA". 6 decimals so
///      amounts line up with how JANUS already handles USDC. Minting is owner-only
///      and capped by a fixed max supply set in the constructor. No tax, no custom
///      transfer hooks, and not upgradeable.
contract JANA is ERC20, Ownable {
    uint8 private constant DECIMALS = 6;

    /// @notice Maximum total supply, in base units (6 decimals). Immutable.
    uint256 public immutable maxSupply;

    error MaxSupplyZero();
    error CapExceeded();

    /// @param maxSupply_ Maximum supply in base units (for example, 1_000_000_000 * 10^6).
    /// @param initialMint_ Amount minted to the deployer at construction, in base units.
    constructor(uint256 maxSupply_, uint256 initialMint_) ERC20("JANA", "JANA") Ownable(msg.sender) {
        if (maxSupply_ == 0) revert MaxSupplyZero();
        if (initialMint_ > maxSupply_) revert CapExceeded();
        maxSupply = maxSupply_;
        if (initialMint_ > 0) {
            _mint(msg.sender, initialMint_);
        }
    }

    function decimals() public pure override returns (uint8) {
        return DECIMALS;
    }

    /// @notice Mint new tokens to `to`. Only the owner. Reverts if the cap would be exceeded.
    function mint(address to, uint256 amount) external onlyOwner {
        if (amount > maxSupply - totalSupply()) revert CapExceeded();
        _mint(to, amount);
    }
}
