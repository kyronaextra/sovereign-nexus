package engine

import (
	"context"
	"testing"

	"github.com/kyronaextra/sovereign-nexus/imper-command/internal/mockseller"
	pb "github.com/kyronaextra/sovereign-nexus/shared-proto/generated/go/nexusv1"
)

// The x402JANA TEST token on Arbitrum Sepolia (testnet only).
const x402jana = "0x4D9b4ea6B9B2E629617dd3309FA90aaC6368c6Bc"

func decreeFor(t *testing.T, token string) *pb.W4RomanDecree {
	t.Helper()
	d := intent()
	b, err := HexBytes(token, 20)
	if err != nil {
		t.Fatal(err)
	}
	d.TokenAddress = b
	return d
}

const unknownToken = "0x9999999999999999999999999999999999999999"

// A token that is not on the allowlist is refused with the typed reason BEFORE any seller is called.
func TestUnlistedTokenIsRefusedBeforeAnySellerIsContacted(t *testing.T) {
	s, srv := seller(func(s *mockseller.Seller) { s.Token = unknownToken })
	defer srv.Close()
	v := confirmed()
	r, _ := newEngine(v, srv.URL).SubmitDecree(context.Background(), decreeFor(t, unknownToken))
	if r.Status != pb.SettlementStatus_SETTLEMENT_STATUS_REJECTED || r.Reason != pb.RejectionReason_TOKEN_NOT_ALLOWLISTED {
		t.Fatalf("want REJECTED / TOKEN_NOT_ALLOWLISTED, got %+v", r)
	}
	if len(v.proposals) != 0 || s.PaymentCount() != 0 {
		t.Fatalf("nothing may be proposed or paid: proposals=%d payments=%d", len(v.proposals), s.PaymentCount())
	}
}

// x402JANA is on the default allowlist: it flows end to end, and the proposals carry its address.
func TestConfiguredTokenFlowsThrough(t *testing.T) {
	s, srv := seller(func(s *mockseller.Seller) { s.Token = x402jana })
	defer srv.Close()
	v := confirmed()
	r, _ := newEngine(v, srv.URL).SubmitDecree(context.Background(), decreeFor(t, x402jana))
	if r.Status != pb.SettlementStatus_SETTLEMENT_STATUS_CONFIRMED || r.AmountUnits != 80000 {
		t.Fatalf("receipt: %+v", r)
	}
	want, _ := HexBytes(x402jana, 20)
	if len(v.proposals) != 2 || string(v.proposals[0].TokenAddress) != string(want) || string(v.proposals[1].TokenAddress) != string(want) {
		t.Fatalf("proposals must carry the x402JANA token: %+v", v.proposals)
	}
	if s.PaymentCount() != 2 {
		t.Fatalf("payments=%d", s.PaymentCount())
	}
}

// The default allowlist still refuses unknown tokens.
func TestConfiguredAllowlistStillRefusesUnknownTokens(t *testing.T) {
	unknown := "0x9999999999999999999999999999999999999999"
	r, _ := newEngine(confirmed()).SubmitDecree(context.Background(), decreeFor(t, unknown))
	if r.Reason != pb.RejectionReason_TOKEN_NOT_ALLOWLISTED {
		t.Fatalf("%+v", r)
	}
}

func TestUSDCStillWorksByDefault(t *testing.T) {
	_, srv := seller(nil)
	defer srv.Close()
	r, _ := newEngine(confirmed(), srv.URL).SubmitDecree(context.Background(), intent())
	if r.Status != pb.SettlementStatus_SETTLEMENT_STATUS_CONFIRMED {
		t.Fatalf("%+v", r)
	}
}

// A listed token is bound to its chain id.
func TestTokenIsBoundToItsChain(t *testing.T) {
	d := decreeFor(t, x402jana)
	d.ChainId = 42161
	r, _ := newEngine(confirmed()).SubmitDecree(context.Background(), d)
	if r.Reason != pb.RejectionReason_TOKEN_NOT_ALLOWLISTED {
		t.Fatalf("%+v", r)
	}
}
