package x402real

// End-to-end: sign with a known key, verify, expect recovery to match.
import (
	"encoding/hex"
	"errors"
	"testing"
	"time"

	"github.com/btcsuite/btcd/btcec/v2"
	"github.com/btcsuite/btcd/btcec/v2/ecdsa"
	"golang.org/x/crypto/sha3"
)

const testKeyHex = "0x1111111111111111111111111111111111111111111111111111111111111111" // TEST ONLY

var (
	testUSDC  = "0xaf88d065e77c8cC2239327C5EDb3A432268e5831" // Circles native USDC on Arbitrum One
	testChain = uint64(42161)
	testName  = "USD Coin"
	testVer   = "2"
)

// SignCompactEIP712Digest signs digest with key, returns x402-style 0x + r||s||v.
func SignCompactEIP712Digest(keyHex string, digest [32]byte) (string, error) {
	b, err := hex.DecodeString(trim0x(keyHex))
	if err != nil || len(b) != 32 {
		return "", errors.New("bad test key")
	}
	priv, _ := btcec.PrivKeyFromBytes(b)
	sig := ecdsa.SignCompact(priv, digest[:], false)
	// btcec v2 compact layout: [header, r, s]; header = 27 + recoveryCode (uncompressed).
	// x402 wire: r [32] || s [32] || v [1] with v = 27 + recoveryCode.
	rec := (sig[0] - 27) & 0x3
	out := make([]byte, 65)
	copy(out[0:32], sig[1:33])
	copy(out[32:64], sig[33:65])
	out[64] = byte(27 + rec)
	return "0x" + hex.EncodeToString(out), nil
}

func trim0x(s string) string {
	if len(s) > 1 && s[:2] == "0x" {
		return s[2:]
	}
	return s
}

func TestDigestMatchesEIP712Shape(t *testing.T) {
	a := TransferWithAuthorizationData{
		From:        "0x4fe146d8c583d6bfa2f872c775665935451294a0",
		To:          "0x1111111111111111111111111111111111111111",
		Value:       "10000",
		ValidAfter:  "0",
		ValidBefore: "4102444800",
		Nonce:       "0x0000000000000000000000000000000000000000000000000000000000000001",
	}
	d1, err := Digest(testName, testVer, testChain, testUSDC, a)
	if err != nil {
		t.Fatalf("digest: %v", err)
	}
	d2, err := Digest(testName, testVer, testChain, testUSDC, a)
	if err != nil || d1 != d2 {
		t.Fatalf("digest not deterministic: %x vs %x", d1, d2)
	}
}

func TestSignVerifyRoundTrip(t *testing.T) {
	a := TransferWithAuthorizationData{
		From:        "0x4fe146d8c583d6bfa2f872c775665935451294a0", // not the test key holder on purpose? -> must be test key
		To:          "0x2222222222222222222222222222222222222222",
		Value:       "25000",
		ValidAfter:  "0",
		ValidBefore: "4102444800",
		Nonce:       "0xdeadbeef00000000000000000000000000000000000000000000000000000000",
	}
	// Derive the test key's address and bind auth.from to it.
	priv, _ := btcec.PrivKeyFromBytes(hexMustDecode(trim0x(testKeyHex)))
	pub := priv.PubKey().SerializeUncompressed()
	h := sha3.NewLegacyKeccak256()
	h.Write(pub[1:])
	addr := "0x" + hex.EncodeToString(h.Sum(nil)[12:])
	a.From = addr

	digest, err := Digest(testName, testVer, testChain, testUSDC, a)
	if err != nil {
		t.Fatalf("digest: %v", err)
	}
	sig, err := SignCompactEIP712Digest(testKeyHex, digest)
	if err != nil {
		t.Fatalf("sign: %v", err)
	}
	rec, err := RecoverAddress(digest, sig)
	if err != nil {
		t.Fatalf("recover: %v", err)
	}
	if rec != addr {
		t.Fatalf("recovered %s, want %s", rec, addr)
	}

	// Facilitator acceptance path
	cfg := Config{Network: "arbitrum", ChainID: testChain, Asset: testUSDC, TokenName: testName, Version: testVer, DryRun: true}
	req := PaymentRequirements{
		Scheme: "exact", Network: "arbitrum", MaxAmountRequired: "20000",
		PayTo: a.To, Asset: testUSDC,
	}
	now := time.Unix(int64(1700000000), 0)
	res := cfg.Verify(req, XPayload{
		X402Version: 1, Scheme: "exact", Network: "arbitrum",
		Payload: AuthorizationSignaturePayload{Signature: sig, Authorization: a},
	}, now)
	if !res.Accepted {
		t.Fatalf("verify rejected: %s", res.Reason)
	}
	if res.RecoveredFrom != addr {
		t.Fatalf("result recovered %s", res.RecoveredFrom)
	}

	// Tamper: change recipient -> must reject
	bad := a
	bad.To = "0x3333333333333333333333333333333333333333"
	resTamper := cfg.Verify(req, XPayload{
		X402Version: 1, Scheme: "exact", Network: "arbitrum",
		Payload: AuthorizationSignaturePayload{Signature: sig, Authorization: bad},
	}, now)
	if resTamper.Accepted {
		t.Fatalf("verify accepted tampered auth")
	}
}

func hexMustDecode(s string) []byte {
	b, err := hex.DecodeString(s)
	if err != nil {
		panic(err)
	}
	return b
}
