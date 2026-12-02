// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

import {Test} from "forge-std/Test.sol";
import {JANA} from "../src/JANA.sol";
import {Ownable} from "@openzeppelin/contracts/access/Ownable.sol";
import {IERC20Errors} from "@openzeppelin/contracts/interfaces/draft-IERC6093.sol";

/// @notice Token unit tests. Wallets are generated at test time (not fixed keys in source).
contract JANATest is Test {
    JANA internal token;

    uint256 internal ownerPk;
    address internal owner;
    uint256 internal alicePk;
    address internal alice;
    uint256 internal bobPk;
    address internal bob;

    uint256 internal constant MAX_SUPPLY = 1_000_000_000 * 1e6;
    uint256 internal constant INITIAL_MINT = 100_000_000 * 1e6;

    /// @dev Fresh secp256k1 key, generated at test time. Never a hard-coded fixture.
    function freshWallet() internal returns (uint256 pk, address addr) {
        // secp256k1 order is just under 2^256; uint128 is safely inside the valid range and not 0.
        pk = bound(uint256(keccak256(abi.encode(vm.randomUint(), address(this), gasleft()))), 1, type(uint128).max);
        addr = vm.addr(pk);
    }

    function setUp() public {
        (ownerPk, owner) = freshWallet();
        (alicePk, alice) = freshWallet();
        (bobPk, bob) = freshWallet();
        vm.prank(owner);
        token = new JANA(MAX_SUPPLY, INITIAL_MINT);
    }

    function test_metadata() public view {
        assertEq(token.name(), "JANA");
        assertEq(token.symbol(), "JANA");
        assertEq(token.maxSupply(), MAX_SUPPLY);
        assertEq(token.owner(), owner);
    }

    function test_decimalsAreSix() public view {
        assertEq(token.decimals(), 6);
    }

    function test_initialMintGoesToDeployer() public view {
        assertEq(token.totalSupply(), INITIAL_MINT);
        assertEq(token.balanceOf(owner), INITIAL_MINT);
        assertEq(token.balanceOf(alice), 0);
    }

    function test_constructorRevertsOnZeroMaxSupply() public {
        vm.expectRevert(JANA.MaxSupplyZero.selector);
        new JANA(0, 0);
    }

    function test_constructorRevertsWhenInitialMintExceedsCap() public {
        vm.expectRevert(JANA.CapExceeded.selector);
        new JANA(100, 101);
    }

    function test_constructorCanMintFullCap() public {
        JANA t = new JANA(MAX_SUPPLY, MAX_SUPPLY);
        assertEq(t.totalSupply(), MAX_SUPPLY);
        assertEq(t.balanceOf(address(this)), MAX_SUPPLY);
    }

    function test_ownerCanMintUpToCap() public {
        uint256 room = MAX_SUPPLY - INITIAL_MINT;
        vm.prank(owner);
        token.mint(alice, room);
        assertEq(token.totalSupply(), MAX_SUPPLY);
        assertEq(token.balanceOf(alice), room);
    }

    function test_mintRevertsOnceCapIsReached() public {
        uint256 room = MAX_SUPPLY - INITIAL_MINT;
        vm.prank(owner);
        token.mint(alice, room);
        vm.prank(owner);
        vm.expectRevert(JANA.CapExceeded.selector);
        token.mint(alice, 1);
    }

    function test_mintRevertsIfAmountWouldExceedCap() public {
        uint256 room = MAX_SUPPLY - INITIAL_MINT;
        vm.prank(owner);
        vm.expectRevert(JANA.CapExceeded.selector);
        token.mint(alice, room + 1);
    }

    function test_nonOwnerCannotMint() public {
        vm.prank(alice);
        vm.expectRevert(abi.encodeWithSelector(Ownable.OwnableUnauthorizedAccount.selector, alice));
        token.mint(alice, 1);
    }

    function test_transferMovesBalance() public {
        vm.prank(owner);
        bool ok = token.transfer(alice, 1_000e6);
        assertTrue(ok);
        assertEq(token.balanceOf(alice), 1_000e6);
        assertEq(token.balanceOf(owner), INITIAL_MINT - 1_000e6);
        assertEq(token.totalSupply(), INITIAL_MINT);
    }

    function test_transferRevertsOnInsufficientBalance() public {
        vm.prank(alice);
        vm.expectRevert(abi.encodeWithSelector(IERC20Errors.ERC20InsufficientBalance.selector, alice, 0, 1));
        token.transfer(bob, 1);
    }

    function test_approveAndTransferFrom() public {
        vm.prank(owner);
        token.approve(alice, 50e6);
        assertEq(token.allowance(owner, alice), 50e6);

        vm.prank(alice);
        bool ok = token.transferFrom(owner, bob, 20e6);
        assertTrue(ok);
        assertEq(token.balanceOf(bob), 20e6);
        assertEq(token.balanceOf(owner), INITIAL_MINT - 20e6);
        assertEq(token.allowance(owner, alice), 30e6);
    }

    function test_transferFromRevertsWithoutAllowance() public {
        vm.prank(alice);
        vm.expectRevert(abi.encodeWithSelector(IERC20Errors.ERC20InsufficientAllowance.selector, alice, 0, 1));
        token.transferFrom(owner, bob, 1);
    }
}
