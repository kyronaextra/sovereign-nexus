// Package imper (IMPER, also called HERMES) — handshake.go implements a minimal x402-style handshake over HTTP 402 Payment Required.
//
// Flow (buyer side):
//  1. GET {seller}/asset/{asset} with header X-Max-Price: <token base units>   (Directive 1: we state our cap)
//  2. Seller answers 402 with a PaymentRequired body listing what it accepts.
//  3. Buyer pays on chain (via JANUS) and retries with X-PAYMENT: base64(JSON PaymentPayload).
//  4. Seller verifies the payment and answers 200 with the asset.
//
// This is a simplified, x402-inspired wire format for Milestone 1, not a full implementation
// of any published x402 spec version.
package imper

import (
	"context"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"strconv"
	"time"
)

const (
	Version        = 1
	HeaderMaxPrice = "X-Max-Price"
	HeaderPayment  = "X-PAYMENT"
	HeaderIntent   = "X-Intent-Id"
	SchemeExact    = "exact"
	NetworkArbSep  = "arbitrum-sepolia"
	ChainIDArbSep  = 421614
)

// PaymentRequirement is one acceptable way to pay, returned in a 402 body.
type PaymentRequirement struct {
	Scheme            string `json:"scheme"`
	Network           string `json:"network"`
	ChainID           uint64 `json:"chainId"`
	MaxAmountRequired string `json:"maxAmountRequired"` // token base units, decimal string
	PayTo             string `json:"payTo"`
	Asset             string `json:"asset"` // token contract
	Resource          string `json:"resource"`
	MaxTimeoutSeconds int    `json:"maxTimeoutSeconds"`
	Extra             Extra  `json:"extra"`
}

type Extra struct {
	SHA256      string `json:"sha256,omitempty"`  // commitment to the full payload
	TwoPart     bool   `json:"twoPart,omitempty"` // seller accepts two-part payment
	Description string `json:"description,omitempty"`
}

// PaymentRequired is the 402 response body.
type PaymentRequired struct {
	X402Version int                  `json:"x402Version"`
	Accepts     []PaymentRequirement `json:"accepts"`
	Error       string               `json:"error,omitempty"`
	// Requires lists extra things the seller wants from the buyer. HERMES refuses identity-type asks.
	Requires []string `json:"requires,omitempty"`
}

func (r PaymentRequirement) Amount() (uint64, error) {
	return strconv.ParseUint(r.MaxAmountRequired, 10, 64)
}

// PaymentPayload proves payment; sent base64-encoded in X-PAYMENT.
type PaymentPayload struct {
	X402Version int    `json:"x402Version"`
	Scheme      string `json:"scheme"`
	Network     string `json:"network"`
	TxHash      string `json:"txHash"`
	IntentID    string `json:"intentId"`
	Part        uint32 `json:"part"`
	TotalParts  uint32 `json:"totalParts"`
	Amount      string `json:"amount"`
}

func EncodePayment(p PaymentPayload) (string, error) {
	b, err := json.Marshal(p)
	if err != nil {
		return "", err
	}
	return base64.StdEncoding.EncodeToString(b), nil
}

func DecodePayment(h string) (PaymentPayload, error) {
	var p PaymentPayload
	b, err := base64.StdEncoding.DecodeString(h)
	if err != nil {
		return p, fmt.Errorf("x402: bad payment header: %w", err)
	}
	return p, json.Unmarshal(b, &p)
}

var ErrNotPaymentRequired = errors.New("x402: seller did not answer 402")

// Client talks to x402 sellers. HTTP is used for the 402 handshake (short timeout: nothing has been
// paid yet). FetchHTTP is used for the post-payment Fetch (longer timeout: money is already sent, so a
// slow seller must not make IMPER lose the content). If FetchHTTP is nil, Fetch falls back to HTTP.
type Client struct {
	HTTP      *http.Client
	FetchHTTP *http.Client
}

// DefaultHandshakeTimeout is the outbound HTTP timeout for the 402 handshake.
// Handshake/Fetch also honor the caller's context deadline (Directive 4).
const DefaultHandshakeTimeout = 10 * time.Second

// DefaultFetchTimeout is the HTTP timeout for Fetch, which runs after payment.
const DefaultFetchTimeout = 60 * time.Second

const fetchMaxAttempts = 3

// fetchRetryDelay is the pause between Fetch attempts (a variable so tests can shorten it).
var fetchRetryDelay = 250 * time.Millisecond

// newHTTPClient returns a client with the given total timeout that never follows redirects: a 3xx
// from the seller must fail closed, not silently GET a different host or lose the 402.
func newHTTPClient(timeout time.Duration) *http.Client {
	return &http.Client{
		Timeout: timeout,
		CheckRedirect: func(_ *http.Request, _ []*http.Request) error {
			return http.ErrUseLastResponse
		},
	}
}

func NewClient() *Client {
	return &Client{
		HTTP:      newHTTPClient(DefaultHandshakeTimeout),
		FetchHTTP: newHTTPClient(DefaultFetchTimeout),
	}
}

func (c *Client) fetchClient() *http.Client {
	if c.FetchHTTP != nil {
		return c.FetchHTTP
	}
	return c.HTTP
}

func assetURL(base, asset string) string {
	return base + "/asset/" + url.PathEscape(asset)
}

// Handshake opens the x402 handshake. ctx should carry the Directive 4 latency deadline.
// Only the price cap and intent id are sent: no identity, keys, or wallet.
func (c *Client) Handshake(ctx context.Context, sellerURL, asset, intentID string, maxPrice uint64) (*PaymentRequired, error) {
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, assetURL(sellerURL, asset), nil)
	if err != nil {
		return nil, err
	}
	req.Header.Set(HeaderMaxPrice, strconv.FormatUint(maxPrice, 10))
	req.Header.Set(HeaderIntent, intentID)
	resp, err := c.HTTP.Do(req)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusPaymentRequired {
		return nil, fmt.Errorf("%w (got %d)", ErrNotPaymentRequired, resp.StatusCode)
	}
	var pr PaymentRequired
	if err := json.NewDecoder(io.LimitReader(resp.Body, 64<<10)).Decode(&pr); err != nil {
		return nil, fmt.Errorf("x402: bad 402 body: %w", err)
	}
	return &pr, nil
}

// Fetch retries the resource with a payment proof and returns the body on 200.
//
// It uses the longer FetchHTTP timeout (the payment is already on chain) and is safe to retry: every
// attempt sends the identical X-PAYMENT proof and intent id, so a seller that already saw the proof
// answers the same way. Only transport errors and 429/502/503/504 are retried (up to 3 attempts); a
// 3xx, any other status, or a cancelled ctx fails immediately. Redirects are never followed.
func (c *Client) Fetch(ctx context.Context, sellerURL, asset string, p PaymentPayload, maxBytes int) ([]byte, error) {
	h, err := EncodePayment(p)
	if err != nil {
		return nil, err
	}
	hc := c.fetchClient()
	var lastErr error
	for attempt := 1; attempt <= fetchMaxAttempts; attempt++ {
		body, retry, err := c.fetchOnce(ctx, hc, sellerURL, asset, h, p.IntentID, maxBytes)
		if err == nil {
			return body, nil
		}
		lastErr = err
		if !retry || attempt == fetchMaxAttempts || ctx.Err() != nil {
			break
		}
		select {
		case <-ctx.Done():
			return nil, lastErr
		case <-time.After(fetchRetryDelay):
		}
	}
	return nil, lastErr
}

// fetchOnce makes one post-payment request. retry reports whether the failure is worth repeating.
func (c *Client) fetchOnce(ctx context.Context, hc *http.Client, sellerURL, asset, header, intentID string, maxBytes int) (body []byte, retry bool, err error) {
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, assetURL(sellerURL, asset), nil)
	if err != nil {
		return nil, false, err
	}
	req.Header.Set(HeaderPayment, header)
	req.Header.Set(HeaderIntent, intentID)
	resp, err := hc.Do(req)
	if err != nil {
		return nil, true, err
	}
	defer resp.Body.Close()
	switch resp.StatusCode {
	case http.StatusOK:
		b, err := io.ReadAll(io.LimitReader(resp.Body, int64(maxBytes)+1))
		if err != nil {
			return nil, true, err
		}
		return b, false, nil
	case http.StatusTooManyRequests, http.StatusBadGateway, http.StatusServiceUnavailable, http.StatusGatewayTimeout:
		return nil, true, fmt.Errorf("x402: seller answered %d after payment", resp.StatusCode)
	default:
		return nil, false, fmt.Errorf("x402: seller answered %d after payment", resp.StatusCode)
	}
}

// WritePaymentRequired writes a 402 response (used by seller agents, including the mock seller).
func WritePaymentRequired(w http.ResponseWriter, pr PaymentRequired) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(http.StatusPaymentRequired)
	_ = json.NewEncoder(w).Encode(pr)
}
