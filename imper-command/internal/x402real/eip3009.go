package x402real

// EIP-3009 TransferWithAuthorization hashing + secp256k1 signature recovery.
// Deliberately minimal dependencies: golang.org/x/crypto/sha3 (Keccak-256 via
// legacy NewLegacyKeccak256) + btcec/v2 secp256k1 ecdsa recovery.

import (
	"encoding/hex"
	"errors"
	"fmt"
	"strings"

	"github.com/btcsuite/btcd/btcec/v2/ecdsa"
	"golang.org/x/crypto/sha3"
)

const keccakDomainType = "EIP712Domain(string name,string version,uint256 chainId,address verifyingContract)"

// keccak256 computes the legacy Keccak-256 digest used by EIP-712.
func keccak256(b ...[]byte) []byte {
	h := sha3.NewLegacyKeccak256()
	for _, x := range b {
		h.Write(x)
	}
	return h.Sum(nil)
}

// EncodeToHex renders bytes as 0x-prefixed hex (EVM style).
func EncodeToHex(b []byte) string { return "0x" + hex.EncodeToString(b) }

// eip712DomainHash builds the typed-data domain separator.
func eip712DomainHash(name, version string, chainID uint64, verifyingContractHex string) ([32]byte, error) {
	var out [32]byte
	contract, err := parseAddr(verifyingContractHex)
	if err != nil {
		return out, fmt.Errorf("verifyingContract: %w", err)
	}
	encTypeHash := keccak256([]byte(keccakDomainType))
	nameHash := keccak256([]byte(name))
	versionHash := keccak256([]byte(version))
	// chainId as 32-byte big-endian (uint256); chainIDs used here fit easily in 32 bytes.
	var chain [32]byte
	chain[30] = byte(chainID >> 8)
	chain[31] = byte(chainID)
	enc := append([]byte{}, encTypeHash[:]...)
	enc = append(enc, nameHash...)
	enc = append(enc, versionHash...)
	enc = append(enc, chain[:]...)
	enc = append(enc, contract[:]...)
	out = [32]byte(keccak256(enc))
	return out, nil
}

// transferWithAuthorizationTypeHash matches EIP-3009 (v2, no EIP-2612 permit fields).
const transferWithAuthorizationTypeHash = "TransferWithAuthorization(address from,address to,uint256 value,uint256 validAfter,uint256 validBefore,bytes32 nonce)"

// Digest computes the EIP-712 digest the USDC settlement contract verifies:
// keccak256(0x1901 || domainSeparator || structHash).
func Digest(name, version string, chainID uint64, usdcHex string, a TransferWithAuthorizationData) ([32]byte, error) {
	var out [32]byte
	domain, err := eip712DomainHash(name, version, chainID, usdcHex)
	if err != nil {
		return out, err
	}
	structHash, err := structHashTransferWithAuth(a)
	if err != nil {
		return out, err
	}
	out = [32]byte(keccak256(append([]byte{0x19, 0x01}, append(domain[:], structHash[:]...)...)))
	return out, nil
}

// DebugHashes exposes intermediate values for diagnostics.
func DebugHashes(name, version string, chainID uint64, usdcHex string, a TransferWithAuthorizationData) (dom [32]byte, st [32]byte, dig [32]byte, err error) {
	dom, err = eip712DomainHash(name, version, chainID, usdcHex)
	if err != nil {
		return
	}
	st, err = structHashTransferWithAuth(a)
	if err != nil {
		return
	}
	dig = [32]byte(keccak256(append([]byte{0x19, 0x01}, append(dom[:], st[:]...)...)))
	return
}

func structHashTransferWithAuth(a TransferWithAuthorizationData) ([32]byte, error) {
	var out [32]byte
	from, err := parseAddr(a.From)
	if err != nil {
		return out, fmt.Errorf("from: %w", err)
	}
	to, err := parseAddr(a.To)
	if err != nil {
		return out, fmt.Errorf("to: %w", err)
	}
	value, err := Big(a.Value)
	if err != nil {
		return out, err
	}
	after, err := Big(a.ValidAfter)
	if err != nil {
		return out, err
	}
	before, err := Big(a.ValidBefore)
	if err != nil {
		return out, err
	}
	nonce, err := parseBytes32(a.Nonce)
	if err != nil {
		return out, err
	}
	fields := make([]byte, 0, 6*32)
	typeHash := keccak256([]byte(transferWithAuthorizationTypeHash))
	fields = append(fields, typeHash[:]...)
	fields = append(fields, from[:]...)
	fields = append(fields, to[:]...)
	fields = append(fields, pad32(value)...)
	fields = append(fields, pad32(after)...)
	fields = append(fields, pad32(before)...)
	fields = append(fields, nonce[:]...)
	out = [32]byte(keccak256(fields))
	return out, nil
}

// RecoverAddress recovers the Ethereum address that produced sig over digest sig
// (x402 style: 65-byte r||s||v, v∈{27,28}).
func RecoverAddress(digest [32]byte, sig65Hex string) (string, error) {
	b, err := hex.DecodeString(strings.TrimPrefix(sig65Hex, "0x"))
	if err != nil || len(b) != 65 {
		return "", errors.New("signature must be 65-byte hex (r||s||v)")
	}
	// x402 wire: 0x + (r[32] || s[32] || v[1]); v in {27,28}.
	recCode := b[64]
	if recCode != 27 && recCode != 28 {
		return "", fmt.Errorf("bad recovery id %d", recCode)
	}
	compact := make([]byte, 65)
	compact[0] = recCode // keep the magic offset (27/28): RecoverCompact expects compactSigMagicOffset + code
	copy(compact[1:33], b[0:32])
	copy(compact[33:65], b[32:64])
	pub, _, err := ecdsa.RecoverCompact(compact, digest[:])
	if err != nil || pub == nil {
		return "", errors.New("recovery failed")
	}
	pubB := pub.SerializeUncompressed()
	if len(pubB) != 65 {
		return "", errors.New("bad pubkey serialization")
	}
	h := keccak256(pubB[1:])
	return EncodeToHex(h[12:]), nil
}

// --- small helpers ---------------------------------------------------------

func parseAddr(h string) ([20]byte, error) {
	var a [20]byte
	b, err := hex.DecodeString(strings.TrimPrefix(h, "0x"))
	if err != nil || len(b) != 20 {
		return a, fmt.Errorf("bad address %q", h)
	}
	copy(a[:], b)
	return a, nil
}

func parseBytes32(h string) ([32]byte, error) {
	var a [32]byte
	b, err := hex.DecodeString(strings.TrimPrefix(h, "0x"))
	if err != nil || len(b) != 32 {
		return a, fmt.Errorf("bad bytes32 %q", h)
	}
	copy(a[:], b)
	return a, nil
}

// pad32 left-pads a big.Int into 32 bytes.
func pad32(v interface{ Bytes() []byte }) []byte {
	b := v.Bytes()
	if len(b) >= 32 {
		return b[len(b)-32:]
	}
	out := make([]byte, 32)
	copy(out[32-len(b):], b)
	return out
}

// NormalizeSigHex verifies hex shape of an X-PAYMENT signature (helper for tests).
func NormalizeSigHex(s string) (string, error) {
	b, err := hex.DecodeString(strings.TrimPrefix(s, "0x"))
	if err != nil || len(b) != 65 {
		return "", errors.New("bad signature hex")
	}
	return EncodeToHex(b), nil
}
