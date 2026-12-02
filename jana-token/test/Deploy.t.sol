// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

import {Test} from "forge-std/Test.sol";
import {Deploy} from "../script/Deploy.s.sol";
import {JANA} from "../src/JANA.sol";

/// @notice Deploy-script tests, including the chain-id guard. Keys are generated at
///         test time; nothing is hard-coded and no live RPC is used.
///
/// `vm.setEnv` is process-global and is not safe across parallel tests. Chain-id and
/// token behavior go through `deployWithConfig` (no env). All env-reading checks live
/// in a single test so they cannot race.
contract DeployTest is Test {
    Deploy internal deploy;

    uint256 internal pk;
    address internal deployer;

    uint256 internal constant DEFAULT_CAP = 1_000_000_000 * 1e6;

    function freshWallet() internal returns (uint256 key, address addr) {
        key = bound(uint256(keccak256(abi.encode(vm.randomUint(), address(this), "deploy-key"))), 1, type(uint128).max);
        addr = vm.addr(key);
    }

    function setUp() public {
        (pk, deployer) = freshWallet();
        deploy = new Deploy();
        vm.deal(deployer, 10 ether);
    }

    function test_constants() public view {
        assertEq(deploy.ARBITRUM_SEPOLIA_CHAIN_ID(), 421614);
        assertEq(deploy.DEFAULT_MAX_SUPPLY(), DEFAULT_CAP);
    }

    function test_guardRevertsOnEthereumMainnet() public {
        vm.chainId(1);
        vm.expectRevert(abi.encodeWithSelector(Deploy.WrongChain.selector, uint256(1)));
        deploy.requireArbitrumSepolia();
        vm.expectRevert(abi.encodeWithSelector(Deploy.WrongChain.selector, uint256(1)));
        deploy.deployWithConfig(pk, DEFAULT_CAP, DEFAULT_CAP);
    }

    function test_guardRevertsOnArbitrumOne() public {
        vm.chainId(42161);
        vm.expectRevert(abi.encodeWithSelector(Deploy.WrongChain.selector, uint256(42161)));
        deploy.deployWithConfig(pk, DEFAULT_CAP, DEFAULT_CAP);
    }

    function test_guardRevertsOnSepolia() public {
        vm.chainId(11155111);
        vm.expectRevert(abi.encodeWithSelector(Deploy.WrongChain.selector, uint256(11155111)));
        deploy.deployWithConfig(pk, DEFAULT_CAP, DEFAULT_CAP);
    }

    function test_guardRevertsOnAnvilDefault() public {
        vm.chainId(31337);
        vm.expectRevert(abi.encodeWithSelector(Deploy.WrongChain.selector, uint256(31337)));
        deploy.deployWithConfig(pk, DEFAULT_CAP, DEFAULT_CAP);
    }

    function test_deployWithConfigOnArbitrumSepolia() public {
        vm.chainId(421614);
        JANA token = deploy.deployWithConfig(pk, DEFAULT_CAP, DEFAULT_CAP);
        assertTrue(address(token).code.length > 0);
        assertEq(token.name(), "JANA");
        assertEq(token.symbol(), "JANA");
        assertEq(token.decimals(), 6);
        assertEq(token.maxSupply(), DEFAULT_CAP);
        assertEq(token.totalSupply(), DEFAULT_CAP);
        assertEq(token.owner(), deployer);
        assertEq(token.balanceOf(deployer), DEFAULT_CAP);
    }

    function test_deployWithConfigCustomSupply() public {
        vm.chainId(421614);
        uint256 cap = 50_000_000 * 1e6;
        uint256 minted = 7_000_000 * 1e6;
        JANA token = deploy.deployWithConfig(pk, cap, minted);
        assertEq(token.maxSupply(), cap);
        assertEq(token.totalSupply(), minted);
        assertEq(token.balanceOf(deployer), minted);
    }

    function test_deployWithConfigRevertsWhenSignerKeyMissing() public {
        vm.chainId(421614);
        vm.expectRevert(Deploy.MissingSignerKey.selector);
        deploy.deployWithConfig(0, DEFAULT_CAP, DEFAULT_CAP);
    }

    /// @dev Sequential on purpose: setEnv would race if these were separate tests.
    function test_runReadsEnvAndGuardsMissingValues() public {
        vm.chainId(421614);

        vm.setEnv("JANUS_SIGNER_PRIVATE_KEY", "0");
        vm.setEnv("ARB_SEPOLIA_RPC_URL", "http://127.0.0.1:9");
        vm.expectRevert(Deploy.MissingSignerKey.selector);
        deploy.readRequiredEnv();
        vm.expectRevert(Deploy.MissingSignerKey.selector);
        deploy.run();

        vm.setEnv("JANUS_SIGNER_PRIVATE_KEY", vm.toString(pk));
        vm.setEnv("ARB_SEPOLIA_RPC_URL", "");
        vm.expectRevert(Deploy.MissingRpcUrl.selector);
        deploy.readRequiredEnv();
        vm.expectRevert(Deploy.MissingRpcUrl.selector);
        deploy.run();

        uint256 cap = 50_000_000 * 1e6;
        uint256 minted = 7_000_000 * 1e6;
        vm.setEnv("ARB_SEPOLIA_RPC_URL", "http://127.0.0.1:9");
        vm.setEnv("JANA_MAX_SUPPLY", vm.toString(cap));
        vm.setEnv("JANA_INITIAL_MINT", vm.toString(minted));

        (uint256 key, string memory rpc) = deploy.readRequiredEnv();
        assertEq(key, pk);
        assertEq(rpc, "http://127.0.0.1:9");

        JANA token = deploy.run();
        assertEq(token.maxSupply(), cap);
        assertEq(token.totalSupply(), minted);
        assertEq(token.owner(), deployer);
        assertEq(token.balanceOf(deployer), minted);
    }
}
