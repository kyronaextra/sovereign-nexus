// SPDX-License-Identifier: MIT
pragma solidity 0.8.30;

/// @notice Source-event fixture for a Base Sepolia message-only smoke test.
/// It does not send CCIP messages and has no token, payment or admin functions.
contract JanaMessageProbe {
    uint256 public constant BASE_SEPOLIA_CHAIN_ID = 84532;
    bytes32 public constant PAYLOAD_HASH = keccak256("JANAX402-PING-V1");

    mapping(bytes32 probeId => bool emitted) public seen;

    error NotBaseSepolia();
    error EmptyNonce();
    error DuplicateProbe();

    event ProbeEmitted(bytes32 indexed probeId, address indexed sender, bytes32 payloadHash);

    constructor() {
        if (block.chainid != BASE_SEPOLIA_CHAIN_ID) revert NotBaseSepolia();
    }

    function emitProbe(bytes32 nonce) external returns (bytes32 probeId) {
        if (block.chainid != BASE_SEPOLIA_CHAIN_ID) revert NotBaseSepolia();
        if (nonce == bytes32(0)) revert EmptyNonce();
        probeId = keccak256(abi.encode(address(this), block.chainid, msg.sender, nonce));
        if (seen[probeId]) revert DuplicateProbe();
        seen[probeId] = true;
        emit ProbeEmitted(probeId, msg.sender, PAYLOAD_HASH);
    }
}
