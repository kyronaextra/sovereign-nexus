package engine

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync"
	"testing"
	"time"

	"google.golang.org/protobuf/proto"

	imper "github.com/kyronaextra/sovereign-nexus/imper-command/internal"
	"github.com/kyronaextra/sovereign-nexus/imper-command/internal/config"
	"github.com/kyronaextra/sovereign-nexus/imper-command/internal/mockseller"
	pb "github.com/kyronaextra/sovereign-nexus/shared-proto/generated/go/nexusv1"
)

const (
	usdc  = "0x75faf114eafb1BDbe2F0316DF893fd58CE46AA4d"
	payTo = "0x1111111111111111111111111111111111111111"
)

type fakeVault struct {
	mu         sync.Mutex
	status     pb.SettlementStatus
	proposals  []*pb.SettlementProposal
	failOnPart int
}

func (f *fakeVault) VerifyAndSettle(_ context.Context, p *pb.SettlementProposal) (*pb.Receipt, error) {
	f.mu.Lock()
	defer f.mu.Unlock()
	f.proposals = append(f.proposals, p)
	if f.failOnPart > 0 && len(f.proposals) == f.failOnPart {
		return nil, errors.New("janus down")
	}
	r := &pb.Receipt{DecreeId: p.DecreeId, Status: f.status, Symmetry: &pb.SymmetryResult{Ok: true}}
	if f.status == pb.SettlementStatus_SETTLEMENT_STATUS_CONFIRMED {
		r.TxHash = fmt.Sprintf("0xfake%02d", len(f.proposals))
		r.AmountUnits = p.AmountUnits
	}
	if f.status == pb.SettlementStatus_SETTLEMENT_STATUS_REVERTED {
		r.TxHash = fmt.Sprintf("0xrev%02d", len(f.proposals))
	}
	return r, nil
}

func seller(mod func(*mockseller.Seller)) (*mockseller.Seller, *httptest.Server) {
	s := &mockseller.Seller{Price: 80000, PayTo: payTo, Token: usdc, Data: []byte(`{"speed":41,"junk":null}`)}
	if mod != nil {
		mod(s)
	}
	return s, httptest.NewServer(s)
}

func intent() *pb.W4RomanDecree {
	tok, _ := HexBytes(usdc, 20)
	payer, _ := HexBytes("0x00000000000000000000000000000000000000aa", 20)
	return &pb.W4RomanDecree{Version: 1, DecreeId: []byte("0123456789abcdef"), IntentClass: pb.IntentClass_INTENT_CLASS_PURCHASE_DATA,
		Asset: pb.AssetClass_ASSET_CLASS_TRAFFIC_DATA, Priority: pb.Priority_PRIORITY_HIGH, MaxPriceUnits: 100000, ChainId: 421614,
		TokenAddress: tok, PayerAddress: payer, ExpiresAtUnix: time.Now().Add(10 * time.Minute).Unix()}
}

func newEngine(v Vault, urls ...string) *Engine { return newEngineCfg(config.Default(), v, urls...) }

func newEngineCfg(c config.Config, v Vault, urls ...string) *Engine {
	for i, u := range urls {
		c.Sellers = append(c.Sellers, config.Seller{ID: fmt.Sprintf("s%d", i), URL: u})
	}
	return New(c, v)
}

func confirmed() *fakeVault { return &fakeVault{status: pb.SettlementStatus_SETTLEMENT_STATUS_CONFIRMED} }

func TestTwoPartHappyPath(t *testing.T) {
	s, srv := seller(nil)
	defer srv.Close()
	v := confirmed()
	r, _ := newEngine(v, srv.URL).SubmitDecree(context.Background(), intent())
	if r.Status != pb.SettlementStatus_SETTLEMENT_STATUS_CONFIRMED || r.AmountUnits != 80000 {
		t.Fatalf("receipt: %+v", r)
	}
	if len(v.proposals) != 2 || v.proposals[0].AmountUnits != 8000 || v.proposals[1].AmountUnits != 72000 {
		t.Fatalf("proposals: %+v", v.proposals)
	}
	p := v.proposals[0]
	wantTo, _ := HexBytes(payTo, 20)
	if string(p.MerchantAddress) != string(wantTo) || p.ChainId != 421614 || len(p.ProposalNonce) != 16 ||
		string(p.ProposalNonce) == string(v.proposals[1].ProposalNonce) || p.Version != 1 ||
		p.Proof.Type != pb.ProofType_PROOF_TYPE_TWO_PART || len(p.Proof.Sha256Commitment) != 32 ||
		p.TotalAmountUnits != 80000 {
		t.Fatalf("bad proposal %+v", p)
	}
	if string(r.Data) != `{"speed":41}` {
		t.Fatalf("mush output %s", r.Data)
	}
	if s.PaymentCount() != 2 || r.TxHash != "0xfake02" {
		t.Fatalf("payments=%d hash=%s", s.PaymentCount(), r.TxHash)
	}
}

func TestNotSentWhenJanusDoesNotSend(t *testing.T) {
	s, srv := seller(nil)
	defer srv.Close()
	v := &fakeVault{status: pb.SettlementStatus_SETTLEMENT_STATUS_NOT_SENT}
	r, _ := newEngine(v, srv.URL).SubmitDecree(context.Background(), intent())
	if r.Status != pb.SettlementStatus_SETTLEMENT_STATUS_NOT_SENT || r.TxHash != "" || r.AmountUnits != 0 || len(r.Data) != 0 {
		t.Fatalf("receipt: %+v", r)
	}
	if s.PaymentCount() != 0 || len(v.proposals) != 1 {
		t.Fatal("no payment proof may be sent to the seller without a tx hash, and part 2 must not be proposed")
	}
}

func TestWrongHashWithholdsSecondPart(t *testing.T) {
	_, srv := seller(func(s *mockseller.Seller) { s.WrongHash = true })
	defer srv.Close()
	v := confirmed()
	r, _ := newEngine(v, srv.URL).SubmitDecree(context.Background(), intent())
	if len(v.proposals) != 1 || !strings.Contains(r.Message, "withheld") || len(r.Data) != 0 {
		t.Fatalf("proposals=%d receipt=%+v", len(v.proposals), r)
	}
}

func TestHashProofModeSinglePayment(t *testing.T) {
	_, srv := seller(func(s *mockseller.Seller) { s.NoTwoPart = true })
	defer srv.Close()
	v := confirmed()
	c := config.Default()
	c.Directives.QualityFloor.Mode = "hash_proof"
	r, _ := newEngineCfg(c, v, srv.URL).SubmitDecree(context.Background(), intent())
	if len(v.proposals) != 1 || v.proposals[0].AmountUnits != 80000 || r.Status != pb.SettlementStatus_SETTLEMENT_STATUS_CONFIRMED {
		t.Fatalf("%+v", r)
	}
}

func TestPriceCeilingTerminates(t *testing.T) {
	_, srv := seller(func(s *mockseller.Seller) { s.Price = 100001 })
	defer srv.Close()
	v := confirmed()
	r, _ := newEngine(v, srv.URL).SubmitDecree(context.Background(), intent())
	if r.Status != pb.SettlementStatus_SETTLEMENT_STATUS_REJECTED || len(v.proposals) != 0 || !strings.Contains(r.Message, "directive 1") {
		t.Fatalf("%+v", r)
	}
}

func TestPrivacyRefusalPivotsToBackup(t *testing.T) {
	_, nosy := seller(func(s *mockseller.Seller) { s.AskIdentity = true })
	defer nosy.Close()
	_, good := seller(nil)
	defer good.Close()
	v := confirmed()
	r, _ := newEngine(v, nosy.URL, good.URL).SubmitDecree(context.Background(), intent())
	if r.SellerId != "s1" || r.Status != pb.SettlementStatus_SETTLEMENT_STATUS_CONFIRMED {
		t.Fatalf("%+v", r)
	}
}

func TestLatencyTimeoutMarksUnstableAndPivots(t *testing.T) {
	_, slow := seller(func(s *mockseller.Seller) { s.Delay = 2 * time.Second })
	defer slow.Close()
	_, fast := seller(nil)
	defer fast.Close()
	v := confirmed()
	c := config.Default()
	c.Directives.Latency.HandshakeTimeoutMs = 100
	e2 := newEngineCfg(c, v, slow.URL, fast.URL)
	start := time.Now()
	r, _ := e2.SubmitDecree(context.Background(), intent())
	if r.SellerId != "s1" {
		t.Fatalf("want backup seller, got %+v", r)
	}
	if !e2.Router.IsUnstable("s0") {
		t.Fatal("slow seller should be marked Unstable")
	}
	if time.Since(start) > 1500*time.Millisecond {
		t.Fatal("timeout not enforced")
	}
}

func TestHermesSendsNoIdentity(t *testing.T) {
	s, srv := seller(nil)
	defer srv.Close()
	_, _ = newEngine(confirmed(), srv.URL).SubmitDecree(context.Background(), intent())
	allowed := map[string]bool{"X-Max-Price": true, "X-Intent-Id": true, "X-Payment": true, "User-Agent": true, "Accept-Encoding": true}
	for _, h := range s.Headers {
		for k := range h {
			if !allowed[http.CanonicalHeaderKey(k)] {
				t.Fatalf("unexpected header sent to seller: %s", k)
			}
		}
	}
	_ = imper.HeaderPayment
}

func TestProposalIsCanonicalW4RomanBinary(t *testing.T) {
	_, srv := seller(nil)
	defer srv.Close()
	v := confirmed()
	_, _ = newEngine(v, srv.URL).SubmitDecree(context.Background(), intent())
	b, err := proto.MarshalOptions{Deterministic: true}.Marshal(v.proposals[0])
	if err != nil {
		t.Fatal(err)
	}
	b2, _ := proto.Marshal(v.proposals[0])
	if string(b) != string(b2) {
		t.Fatal("IMPER must emit one canonical encoding (JANUS rejects any other)")
	}
}

func TestRejectsMalformedDecree(t *testing.T) {
	i := intent()
	i.DecreeId = []byte("short")
	r, _ := newEngine(confirmed()).SubmitDecree(context.Background(), i)
	if r.Status != pb.SettlementStatus_SETTLEMENT_STATUS_REJECTED {
		t.Fatalf("%+v", r)
	}
}

func TestRejectsExpiredIntent(t *testing.T) {
	i := intent()
	i.ExpiresAtUnix = time.Now().Add(-time.Second).Unix()
	r, _ := newEngine(confirmed()).SubmitDecree(context.Background(), i)
	if r.Status != pb.SettlementStatus_SETTLEMENT_STATUS_REJECTED {
		t.Fatalf("%+v", r)
	}
}

func TestGrpcErrorAfterPartOneReportsPartial(t *testing.T) {
	_, srv := seller(nil)
	defer srv.Close()
	v := confirmed()
	v.failOnPart = 2
	r, _ := newEngine(v, srv.URL).SubmitDecree(context.Background(), intent())
	if r.Status != pb.SettlementStatus_SETTLEMENT_STATUS_PARTIAL {
		t.Fatalf("want PARTIAL, got %v (%+v)", r.Status, r)
	}
	if r.TxHash != "0xfake01" || r.AmountUnits != 8000 {
		t.Fatalf("confirmed part 1 must survive: hash=%q amount=%d", r.TxHash, r.AmountUnits)
	}
	if len(r.Payments) != 1 || r.Payments[0].Status != pb.SettlementStatus_SETTLEMENT_STATUS_CONFIRMED {
		t.Fatalf("payments: %+v", r.Payments)
	}
	if !strings.Contains(r.Message, "JANUS unavailable on part 2") {
		t.Fatalf("message: %s", r.Message)
	}
}

func TestPartTwoRejectedKeepsPartOneHash(t *testing.T) {
	_, srv := seller(nil)
	defer srv.Close()
	seq := &seqVault{first: confirmed(), second: &fakeVault{status: pb.SettlementStatus_SETTLEMENT_STATUS_REJECTED}}
	r, _ := newEngine(seq, srv.URL).SubmitDecree(context.Background(), intent())
	if r.Status != pb.SettlementStatus_SETTLEMENT_STATUS_PARTIAL || r.TxHash != "0xfake01" || r.AmountUnits != 8000 {
		t.Fatalf("%+v", r)
	}
}

type seqVault struct {
	first, second Vault
	n             int
	mu            sync.Mutex
}

func (s *seqVault) VerifyAndSettle(ctx context.Context, p *pb.SettlementProposal) (*pb.Receipt, error) {
	s.mu.Lock()
	s.n++
	n := s.n
	s.mu.Unlock()
	if n == 1 {
		return s.first.VerifyAndSettle(ctx, p)
	}
	return s.second.VerifyAndSettle(ctx, p)
}

func TestWrongHashAfterPartOneReportsPartial(t *testing.T) {
	_, srv := seller(func(s *mockseller.Seller) { s.WrongHash = true })
	defer srv.Close()
	r, _ := newEngine(confirmed(), srv.URL).SubmitDecree(context.Background(), intent())
	if r.Status != pb.SettlementStatus_SETTLEMENT_STATUS_PARTIAL || r.TxHash != "0xfake01" || r.AmountUnits != 8000 {
		t.Fatalf("%+v", r)
	}
}

func TestSellerGoneAfterPartOneReportsPartial(t *testing.T) {
	_, srv := seller(nil)
	v := &closingVault{inner: confirmed(), close: srv.Close}
	r, _ := newEngine(v, srv.URL).SubmitDecree(context.Background(), intent())
	if r.Status != pb.SettlementStatus_SETTLEMENT_STATUS_PARTIAL || r.AmountUnits != 8000 || len(v.inner.proposals) != 1 {
		t.Fatalf("proposals=%d receipt=%+v", len(v.inner.proposals), r)
	}
	if !strings.Contains(r.Message, "withheld") {
		t.Fatalf("message: %s", r.Message)
	}
}

func TestGrpcErrorOnPartOneStaysNotSent(t *testing.T) {
	_, srv := seller(nil)
	defer srv.Close()
	v := confirmed()
	v.failOnPart = 1
	r, _ := newEngine(v, srv.URL).SubmitDecree(context.Background(), intent())
	if r.Status != pb.SettlementStatus_SETTLEMENT_STATUS_NOT_SENT || r.AmountUnits != 0 || r.TxHash != "" {
		t.Fatalf("%+v", r)
	}
}

func TestProposalsCarryTotalAmount(t *testing.T) {
	_, srv := seller(nil)
	defer srv.Close()
	v := confirmed()
	_, _ = newEngine(v, srv.URL).SubmitDecree(context.Background(), intent())
	for _, p := range v.proposals {
		if p.TotalAmountUnits != 80000 || p.TotalParts != 2 {
			t.Fatalf("proposal %d: total=%d parts=%d", p.Part, p.TotalAmountUnits, p.TotalParts)
		}
	}
}

func TestRevertedPartKeepsHashAndReportsPartial(t *testing.T) {
	_, srv := seller(nil)
	defer srv.Close()
	v := &fakeVault{status: pb.SettlementStatus_SETTLEMENT_STATUS_REVERTED}
	r, _ := newEngine(v, srv.URL).SubmitDecree(context.Background(), intent())
	if r.Status != pb.SettlementStatus_SETTLEMENT_STATUS_REVERTED {
		t.Fatalf("want REVERTED, got %v (%+v)", r.Status, r)
	}
	if r.TxHash != "0xrev01" || r.AmountUnits != 0 {
		t.Fatalf("revert hash=%q amount=%d", r.TxHash, r.AmountUnits)
	}
	if len(r.Payments) != 1 || r.Payments[0].Status != pb.SettlementStatus_SETTLEMENT_STATUS_REVERTED {
		t.Fatalf("payments: %+v", r.Payments)
	}
}

func TestRevertedPartOneThenStoppedReportsPartial(t *testing.T) {
	_, srv := seller(nil)
	defer srv.Close()
	seq := &seqVault{first: &fakeVault{status: pb.SettlementStatus_SETTLEMENT_STATUS_REVERTED}, second: confirmed()}
	r, _ := newEngine(seq, srv.URL).SubmitDecree(context.Background(), intent())
	if r.Status != pb.SettlementStatus_SETTLEMENT_STATUS_REVERTED || r.TxHash != "0xrev01" {
		t.Fatalf("%+v", r)
	}
}

// fix 9: with a read-only RPC configured, ReportedChainState is filled.
func TestReportedChainStateFromRPC(t *testing.T) {
	rpc := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		var req struct {
			Method string `json:"method"`
		}
		_ = json.NewDecoder(r.Body).Decode(&req)
		var result string
		switch req.Method {
		case "eth_chainId":
			result = "0x66eee" // 421614
		case "eth_call":
			result = "0x" + strings.Repeat("0", 58) + "4c4b40" // 5_000_000
		case "eth_getTransactionCount":
			result = "0x7"
		}
		_ = json.NewEncoder(w).Encode(map[string]any{"jsonrpc": "2.0", "id": 1, "result": result})
	}))
	defer rpc.Close()
	t.Setenv("TEST_IMPER_RPC", rpc.URL)

	_, srv := seller(nil)
	defer srv.Close()
	v := confirmed()
	c := config.Default()
	c.RPCURLEnv = "TEST_IMPER_RPC"
	_, _ = newEngineCfg(c, v, srv.URL).SubmitDecree(context.Background(), intent())
	if len(v.proposals) == 0 || v.proposals[0].Reported == nil {
		t.Fatal("reported chain state must be filled")
	}
	if v.proposals[0].Reported.PayerUsdcUnits != 5_000_000 || v.proposals[0].Reported.PayerNonce != 7 {
		t.Fatalf("reported: %+v", v.proposals[0].Reported)
	}
}

// fix 9: a broken RPC leaves Reported nil (JANUS then reads the chain itself).
func TestReportedNilWhenRPCFails(t *testing.T) {
	t.Setenv("TEST_IMPER_RPC", "http://127.0.0.1:1")
	_, srv := seller(nil)
	defer srv.Close()
	v := confirmed()
	c := config.Default()
	c.RPCURLEnv = "TEST_IMPER_RPC"
	_, _ = newEngineCfg(c, v, srv.URL).SubmitDecree(context.Background(), intent())
	if len(v.proposals) > 0 && v.proposals[0].Reported != nil {
		t.Fatalf("reported should be nil, got %+v", v.proposals[0].Reported)
	}
}

type closingVault struct {
	inner *fakeVault
	close func()
	once  sync.Once
}

func (c *closingVault) VerifyAndSettle(ctx context.Context, p *pb.SettlementProposal) (*pb.Receipt, error) {
	r, err := c.inner.VerifyAndSettle(ctx, p)
	c.once.Do(c.close)
	return r, err
}
