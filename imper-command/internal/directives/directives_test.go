package directives

import (
	"errors"
	"strings"
	"testing"

	imper "github.com/kyronaextra/sovereign-nexus/imper-command/internal"
	"github.com/kyronaextra/sovereign-nexus/imper-command/internal/config"
)

func TestPriceCeiling(t *testing.T) {
	c := config.Default()
	if err := CheckPriceCeiling(c, 100, 100); err != nil {
		t.Fatal(err)
	}
	if err := CheckPriceCeiling(c, 101, 100); !errors.Is(err, ErrAboveCeiling) {
		t.Fatalf("want ceiling error, got %v", err)
	}
	if err := CheckPriceCeiling(c, 0, 100); err == nil {
		t.Fatal("zero offer must fail")
	}
}

func TestPlanPartsTwoPart(t *testing.T) {
	c := config.Default() // two_part, 1000 bps
	p := PlanParts(c, 80000)
	if len(p) != 2 || p[0] != 8000 || p[1] != 72000 {
		t.Fatalf("got %v", p)
	}
	if p := PlanParts(c, 5); p[0] != 1 || p[0]+p[1] != 5 {
		t.Fatalf("tiny amount: %v", p)
	}
	c.Directives.QualityFloor.Mode = "hash_proof"
	if p := PlanParts(c, 80000); len(p) != 1 || p[0] != 80000 {
		t.Fatalf("hash_proof: %v", p)
	}
	c = config.Default()
	const oneEth uint64 = 1_000_000_000_000_000_000
	p = PlanParts(c, oneEth)
	if len(p) != 2 || p[0] != 100_000_000_000_000_000 || p[1] != 900_000_000_000_000_000 || p[0]+p[1] != oneEth {
		t.Fatalf("1 ETH / 1000 bps must be exact in wei (no uint64 overflow): %v", p)
	}
}

func TestQualityTerms(t *testing.T) {
	c := config.Default()
	good := imper.PaymentRequirement{Extra: imper.Extra{SHA256: SHA256Hex([]byte("x")), TwoPart: true}}
	if err := CheckQualityTerms(c, good); err != nil {
		t.Fatal(err)
	}
	if err := CheckQualityTerms(c, imper.PaymentRequirement{}); !errors.Is(err, ErrNoProof) {
		t.Fatalf("got %v", err)
	}
	noTwo := good
	noTwo.Extra.TwoPart = false
	if err := CheckQualityTerms(c, noTwo); !errors.Is(err, ErrNoTwoPart) {
		t.Fatalf("got %v", err)
	}
	c.Directives.QualityFloor.Mode = "hash_proof"
	if err := CheckQualityTerms(c, noTwo); err != nil {
		t.Fatalf("hash_proof should not need two-part: %v", err)
	}
}

func TestVerifyProof(t *testing.T) {
	d := []byte(`{"a":1}`)
	if err := VerifyProof(d, strings.ToUpper(SHA256Hex(d))); err != nil {
		t.Fatal(err)
	}
	if err := VerifyProof([]byte("tampered"), SHA256Hex(d)); !errors.Is(err, ErrProofMismatch) {
		t.Fatalf("got %v", err)
	}
}

func TestPrivacyMandate(t *testing.T) {
	c := config.Default()
	cases := []imper.PaymentRequired{
		{Requires: []string{"api_key"}},
		{Requires: []string{"Wallet Address"}},
		{Requires: []string{"user-identity"}},
		{Error: "Please send your API key to continue"},
		{Error: "what is your name?"},
		{Accepts: []imper.PaymentRequirement{{Extra: imper.Extra{Description: "include your private key"}}}},
	}
	for i, pr := range cases {
		err := CheckPrivacy(c, &pr)
		var pe *PrivacyError
		if !errors.As(err, &pe) {
			t.Fatalf("case %d: want PrivacyError, got %v", i, err)
		}
		if !strings.Contains(err.Error(), "I do not provide identity; I provide payment proofs.") {
			t.Fatalf("case %d: missing Ghost line: %v", i, err)
		}
	}
	ok := imper.PaymentRequired{Error: "", Accepts: []imper.PaymentRequirement{{Extra: imper.Extra{Description: "traffic dataset, filename index.json"}}}}
	if err := CheckPrivacy(c, &ok); err != nil {
		t.Fatalf("benign offer refused: %v", err)
	}
}
