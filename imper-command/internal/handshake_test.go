package imper

import (
	"context"
	"errors"
	"io"
	"net/http"
	"net/http/httptest"
	"sync/atomic"
	"testing"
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
