// SPDX-License-Identifier: MIT
pragma solidity 0.8.30;

import {ERC20} from "@openzeppelin/contracts/token/ERC20/ERC20.sol";

/// @notice Candidate fixed-supply JANA token. No owner, upgrade, mint, or pause role.
contract JANA is ERC20 {
    error ZeroSupply();

    /// @param treasury Initial recipient. Supply is in the smallest units.
    /// @param initialSupplyUnits Fixed initial supply, in smallest units.
    constructor(address treasury, uint256 initialSupplyUnits)
        ERC20("JANA", "x402JANA")
    {
        if (initialSupplyUnits == 0) revert ZeroSupply();
        _mint(treasury, initialSupplyUnits);
    }
}
