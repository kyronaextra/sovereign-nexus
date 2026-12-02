package engine

import (
	"context"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync"
	"testing"

	pb "github.com/kyronaextra/sovereign-nexus/shared-proto/generated/go/nexusv1"
)

// fakeRPC answers the three read-only methods; nonce and balance change after every
// getTransactionCount so per-part freshness is observable.
type fakeRPC struct {
	mu      sync.Mutex
	methods []string
	nonce   uint64
	balance string
	broken  bool
}

func (f *fakeRPC) handler(w http.ResponseWriter, r *http.Request) {
	var req struct {
		ID     any    `json:"id"`
		Method string `json:"method"`
	}
	b, _ := io.ReadAll(r.Body)
	_ = json.Unmarshal(b, &req)
	f.mu.Lock()
	defer f.mu.Unlock()
	f.methods = append(f.methods, req.Method)
	if f.broken {
		_, _ = fmt.Fprintf(w, `{"jsonrpc":"2.0","id":1,"error":{"code":-32000,"message":"boom"}}`)
		return
	}
	var res string
	switch req.Method {
	case "eth_chainId":
		res = "0x66eee"
	case "eth_call":
		res = f.balance
	case "eth_getTransactionCount":
		res = fmt.Sprintf("0x%x", f.nonce)
		f.nonce++
	}
	_, _ = fmt.Fprintf(w, `{"jsonrpc":"2.0","id":1,"result":%q}`, res)
}

func reporterFor(t *testing.T, f *fakeRPC) *RPCReporter {
	srv := httptest.NewServer(http.HandlerFunc(f.handler))
	t.Cleanup(srv.Close)
	t.Setenv("TEST_IMPER_RPC_URL", srv.URL+"/?key=not-a-real-secret")
	return NewRPCReporter("TEST_IMPER_RPC_URL")
}

var tokenAddr, payerAddr = make([]byte, 20), make([]byte, 20)

func TestReporterReadsChainState(t *testing.T) {
	f := &fakeRPC{nonce: 7, balance: fmt.Sprintf("0x%064x", 5_000_000)} // 32-byte ABI word, built at run time
	r := reporterFor(t, f)
	got := r.Report(context.Background(), tokenAddr, payerAddr)
	if got == nil || got.ChainId != 421614 || got.PayerTokenUnits != 5_000_000 || got.PayerNonce != 7 {
		t.Fatalf("report = %+v", got)
	}
	for _, m := range f.methods {
		if !readOnlyMethods[m] {
			t.Fatalf("non-read-only method called: %s", m)
		}
	}
}

func TestReporterFailsToNil(t *testing.T) {
	// RPC error, balance above uint64, unset env, bad address lengths: nil (report nothing).
	if r := reporterFor(t, &fakeRPC{broken: true}); r.Report(context.Background(), tokenAddr, payerAddr) != nil {
		t.Fatal("rpc error must yield nil")
	}
	huge := "0x" + strings.Repeat("f", 64)
	if r := reporterFor(t, &fakeRPC{balance: huge}); r.Report(context.Background(), tokenAddr, payerAddr) != nil {
		t.Fatal("balance above uint64 must yield nil, never a truncated value")
	}
	if r := NewRPCReporter("TEST_IMPER_RPC_URL_UNSET"); r.Report(context.Background(), tokenAddr, payerAddr) != nil {
		t.Fatal("unset env must yield nil")
	}
	if r := reporterFor(t, &fakeRPC{balance: "0x1"}); r.Report(context.Background(), tokenAddr[:3], payerAddr) != nil {
		t.Fatal("bad token length must yield nil")
	}
}

func TestReporterRefusesNonReadOnlyMethods(t *testing.T) {
	r := reporterFor(t, &fakeRPC{})
	for _, m := range []string{"eth_sendRawTransaction", "eth_sendTransaction", "eth_sign", "personal_sign"} {
		if _, err := r.call(context.Background(), m, nil); err == nil || !strings.Contains(err.Error(), "not read-only") {
			t.Fatalf("%s: want refusal, got %v", m, err)
		}
	}
}

func TestReporterErrorsNeverCarryTheURL(t *testing.T) {
	t.Setenv("TEST_IMPER_RPC_URL", "http://127.0.0.1:1/?key=not-a-real-secret")
	r := NewRPCReporter("TEST_IMPER_RPC_URL")
	_, err := r.call(context.Background(), "eth_chainId", []any{})
	if err == nil || strings.Contains(err.Error(), "not-a-real-secret") || strings.Contains(err.Error(), "127.0.0.1") {
		t.Fatalf("error leaks the URL or is nil: %v", err)
	}
}

// recordingReporter counts calls and returns a distinct nonce per call.
type recordingReporter struct{ n uint64 }

func (r *recordingReporter) Report(context.Context, []byte, []byte) *pb.ReportedChainState {
	r.n++
	return &pb.ReportedChainState{ChainId: 421614, PayerTokenUnits: 1, PayerNonce: 6 + r.n}
}

func TestReportedStateIsReadPerPart(t *testing.T) {
	_, srv := seller(nil)
	defer srv.Close()
	v := confirmed()
	e := newEngine(v, srv.URL)
	rep := &recordingReporter{}
	e.Reporter = rep
	out, err := e.SubmitDecree(context.Background(), intent())
	if err != nil {
		t.Fatal(err)
	}
	if out.GetStatus() != pb.SettlementStatus_SETTLEMENT_STATUS_CONFIRMED {
		t.Fatalf("status %v: %s", out.GetStatus(), out.GetMessage())
	}
	if len(v.proposals) != 2 || rep.n != 2 {
		t.Fatalf("proposals=%d reports=%d", len(v.proposals), rep.n)
	}
	if v.proposals[0].GetReported().GetPayerNonce() == v.proposals[1].GetReported().GetPayerNonce() {
		t.Fatal("part 2 reused part 1's reported state")
	}
}

func TestNoReporterReportsNothing(t *testing.T) {
	_, srv := seller(nil)
	defer srv.Close()
	v := confirmed()
	e := newEngine(v, srv.URL)
	if _, err := e.SubmitDecree(context.Background(), intent()); err != nil {
		t.Fatal(err)
	}
	for _, p := range v.proposals {
		if p.GetReported() != nil {
			t.Fatal("no reporter configured, but a ReportedChainState was sent")
		}
	}
}
