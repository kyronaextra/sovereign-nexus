package imper

import (
	"context"
	"errors"
	"io"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"
)

func TestPaymentRoundTrip(t *testing.T) {
	p := PaymentPayload{X402Version: 1, Scheme: SchemeExact, Network: NetworkArbSep, TxHash: "0xabc", IntentID: "i1", Part: 1, TotalParts: 2, Amount: "8000"}
	h, err := EncodePayment(p)
	if err != nil {
		t.Fatal(err)
	}
	got, err := DecodePayment(h)
	if err != nil || got != p {
		t.Fatalf("%v %+v", err, got)
	}
	if _, err := DecodePayment("!!!"); err == nil {
		t.Fatal("bad header must fail")
	}
}

func TestNewClientHasTimeoutAndDoesNotFollowRedirects(t *testing.T) {
	c := NewClient()
	if c.HTTP == nil {
		t.Fatal("nil HTTP client")
	}
	if c.HTTP.Timeout != DefaultHandshakeTimeout {
		t.Fatalf("timeout: got %v want %v", c.HTTP.Timeout, DefaultHandshakeTimeout)
	}

	var hops atomic.Int32
	final := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		hops.Add(1)
		w.WriteHeader(http.StatusPaymentRequired)
		_, _ = io.WriteString(w, `{}`)
	}))
	defer final.Close()

	redir := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		hops.Add(1)
		http.Redirect(w, r, final.URL+"/asset/x", http.StatusFound)
	}))
	defer redir.Close()

	req, err := http.NewRequest(http.MethodGet, redir.URL+"/asset/x", nil)
	if err != nil {
		t.Fatal(err)
	}
	resp, err := c.HTTP.Do(req)
	if err != nil {
		t.Fatal(err)
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusFound {
		t.Fatalf("expected 302 without following, got %d", resp.StatusCode)
	}
	if got := hops.Load(); got != 1 {
		t.Fatalf("followed redirect: hops=%d", got)
	}
}

func TestHandshakeDoesNotFollowRedirect(t *testing.T) {
	final := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		t.Errorf("final seller was reached; redirect should not have been followed")
		w.WriteHeader(http.StatusPaymentRequired)
		_, _ = io.WriteString(w, `{"x402Version":1}`)
	}))
	defer final.Close()

	redir := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		http.Redirect(w, r, final.URL+"/asset/x", http.StatusFound)
	}))
	defer redir.Close()

	_, err := NewClient().Handshake(context.Background(), redir.URL, "x", "intent-1", 100)
	if err == nil {
		t.Fatal("expected handshake to fail closed on a redirect")
	}
	if !errors.Is(err, ErrNotPaymentRequired) {
		t.Fatalf("want ErrNotPaymentRequired, got %v", err)
	}
}

// A hung seller must not hang IMPER even if the caller passes a context with no deadline.
func TestQA_HandshakeTimesOutOnHungSeller(t *testing.T) {
	release := make(chan struct{})
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		select {
		case <-release:
		case <-time.After(30 * time.Second):
		}
	}))
	defer srv.Close()
	defer close(release)
	start := time.Now()
	_, err := NewClient().Handshake(context.Background(), srv.URL, "x", "intent-qa", 100)
	el := time.Since(start)
	t.Logf("handshake returned after %v err=%v", el.Round(100*time.Millisecond), err)
	if err == nil {
		t.Fatal("expected a timeout error")
	}
	if el < 9*time.Second || el > 12*time.Second {
		t.Fatalf("expected ~10s timeout, got %v", el)
	}
}

// Redirect to the same path must never spin, and a seller on another host is not contacted
// (see TestHandshakeDoesNotFollowRedirect). Exactly one request is issued.
func TestQA_RedirectLoopDoesNotSpin(t *testing.T) {
	var n int
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		n++
		http.Redirect(w, r, r.URL.Path, http.StatusTemporaryRedirect)
	}))
	defer srv.Close()
	_, err := NewClient().Handshake(context.Background(), srv.URL, "x", "intent-qa", 100)
	if err == nil || n != 1 {
		t.Fatalf("want error and exactly 1 request, got err=%v requests=%d", err, n)
	}
}

func fetchPayload() PaymentPayload {
	return PaymentPayload{X402Version: 1, Scheme: SchemeExact, Network: NetworkArbSep, TxHash: "0xabc", IntentID: "i-fetch", Part: 1, TotalParts: 1, Amount: "8000"}
}

func TestNewClientFetchTimeoutIsLongerThanHandshake(t *testing.T) {
	c := NewClient()
	if c.FetchHTTP == nil || c.FetchHTTP.Timeout != DefaultFetchTimeout || c.FetchHTTP.Timeout <= c.HTTP.Timeout {
		t.Fatalf("fetch timeout %v must be set and longer than handshake %v", c.FetchHTTP.Timeout, c.HTTP.Timeout)
	}
	if c.FetchHTTP.CheckRedirect == nil {
		t.Fatal("fetch client must not follow redirects")
	}
}

// A slow seller that would blow the short handshake timeout must still deliver after payment.
func TestFetchUsesItsOwnLongerTimeout(t *testing.T) {
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		time.Sleep(400 * time.Millisecond)
		_, _ = io.WriteString(w, "content")
	}))
	defer srv.Close()
	c := &Client{HTTP: newHTTPClient(100 * time.Millisecond), FetchHTTP: newHTTPClient(5 * time.Second)}
	if _, err := c.Handshake(context.Background(), srv.URL, "x", "i", 1); err == nil {
		t.Fatal("handshake client should have timed out")
	}
	b, err := c.Fetch(context.Background(), srv.URL, "x", fetchPayload(), 1024)
	if err != nil || string(b) != "content" {
		t.Fatalf("fetch: %q %v", b, err)
	}
}

// A transient 503 is retried with the identical payment proof and intent id.
func TestFetchRetriesTransientFailureWithSameProof(t *testing.T) {
	old := fetchRetryDelay
	fetchRetryDelay = time.Millisecond
	defer func() { fetchRetryDelay = old }()
	var n atomic.Int32
	var mu sync.Mutex
	var proofs, intents []string
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		mu.Lock()
		proofs = append(proofs, r.Header.Get(HeaderPayment))
		intents = append(intents, r.Header.Get(HeaderIntent))
		mu.Unlock()
		if n.Add(1) == 1 {
			w.WriteHeader(http.StatusServiceUnavailable)
			return
		}
		_, _ = io.WriteString(w, "content")
	}))
	defer srv.Close()
	b, err := NewClient().Fetch(context.Background(), srv.URL, "x", fetchPayload(), 1024)
	if err != nil || string(b) != "content" {
		t.Fatalf("fetch: %q %v", b, err)
	}
	if n.Load() != 2 {
		t.Fatalf("want 2 requests, got %d", n.Load())
	}
	if proofs[0] == "" || proofs[0] != proofs[1] || intents[0] != "i-fetch" || intents[0] != intents[1] {
		t.Fatalf("retry must reuse the same proof/intent: %v %v", proofs, intents)
	}
}

// Redirects and client errors are not retried and are never followed.
func TestFetchDoesNotRetryOrFollowRedirectsOrClientErrors(t *testing.T) {
	old := fetchRetryDelay
	fetchRetryDelay = time.Millisecond
	defer func() { fetchRetryDelay = old }()
	for _, code := range []int{http.StatusFound, http.StatusPaymentRequired, http.StatusForbidden} {
		var n atomic.Int32
		final := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			t.Errorf("redirect target must not be contacted")
		}))
		srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			n.Add(1)
			if code == http.StatusFound {
				http.Redirect(w, r, final.URL, code)
				return
			}
			w.WriteHeader(code)
		}))
		_, err := NewClient().Fetch(context.Background(), srv.URL, "x", fetchPayload(), 1024)
		if err == nil || !strings.Contains(err.Error(), "after payment") || n.Load() != 1 {
			t.Fatalf("code %d: err=%v requests=%d", code, err, n.Load())
		}
		srv.Close()
		final.Close()
	}
}

// Persistent 5xx gives up after fetchMaxAttempts and returns the error.
func TestFetchGivesUpAfterMaxAttempts(t *testing.T) {
	old := fetchRetryDelay
	fetchRetryDelay = time.Millisecond
	defer func() { fetchRetryDelay = old }()
	var n atomic.Int32
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		n.Add(1)
		w.WriteHeader(http.StatusBadGateway)
	}))
	defer srv.Close()
	if _, err := NewClient().Fetch(context.Background(), srv.URL, "x", fetchPayload(), 1024); err == nil {
		t.Fatal("expected error")
	}
	if n.Load() != fetchMaxAttempts {
		t.Fatalf("want %d attempts, got %d", fetchMaxAttempts, n.Load())
	}
}
