// SPDX-License-Identifier: MIT
pragma solidity 0.8.30;

import {AccessControl} from "@openzeppelin/contracts/access/AccessControl.sol";
import {ERC20} from "@openzeppelin/contracts/token/ERC20/ERC20.sol";
import {ERC20Capped} from "@openzeppelin/contracts/token/ERC20/extensions/ERC20Capped.sol";

contract JANA is ERC20Capped, AccessControl {
    uint256 public constant SUPPLY_CAP_UNITS = 1_000_000 * 10 ** 18;
    bytes32 public constant MINTER_ROLE = keccak256("MINTER_ROLE");

    error InvalidRoleOrTreasuryAddress();

    /// @param treasury Recipient of any initial mint.
    /// @param initialSupplyUnits Amount minted at launch, in the smallest units.
    /// @param admin Wallet allowed to grant and revoke minter permissions.
    /// @param minter Wallet initially allowed to mint within the remaining cap.
    constructor(address treasury, uint256 initialSupplyUnits, address admin, address minter)
        ERC20("JANA", "x402JANA")
        ERC20Capped(SUPPLY_CAP_UNITS)
    {
        if (treasury == address(0) || admin == address(0) || minter == address(0)) {
            revert InvalidRoleOrTreasuryAddress();
        }
        _grantRole(DEFAULT_ADMIN_ROLE, admin);
        _grantRole(MINTER_ROLE, minter);
        if (initialSupplyUnits != 0) _mint(treasury, initialSupplyUnits);
    }

    function mint(address to, uint256 amountUnits) external onlyRole(MINTER_ROLE) {
        _mint(to, amountUnits);
    }
}
