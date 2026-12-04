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

type Client struct {
	HTTP *http.Client
}

// DefaultHandshakeTimeout is the outbound HTTP timeout used by NewClient.
// Handshake/Fetch also honor the caller's context deadline (Directive 4).
const DefaultHandshakeTimeout = 10 * time.Second

func NewClient() *Client {
	return &Client{HTTP: &http.Client{
		Timeout: DefaultHandshakeTimeout,
		// Never follow redirects: a 3xx from the seller must fail closed, not
		// silently GET a different host or lose the 402 Payment Required.
		CheckRedirect: func(_ *http.Request, _ []*http.Request) error {
			return http.ErrUseLastResponse
		},
	}}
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
func (c *Client) Fetch(ctx context.Context, sellerURL, asset string, p PaymentPayload, maxBytes int) ([]byte, error) {
	h, err := EncodePayment(p)
	if err != nil {
		return nil, err
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, assetURL(sellerURL, asset), nil)
	if err != nil {
		return nil, err
	}
	req.Header.Set(HeaderPayment, h)
	req.Header.Set(HeaderIntent, p.IntentID)
	resp, err := c.HTTP.Do(req)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return nil, fmt.Errorf("x402: seller answered %d after payment", resp.StatusCode)
	}
	return io.ReadAll(io.LimitReader(resp.Body, int64(maxBytes)+1))
}

// WritePaymentRequired writes a 402 response (used by seller agents, including the mock seller).
func WritePaymentRequired(w http.ResponseWriter, pr PaymentRequired) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(http.StatusPaymentRequired)
	_ = json.NewEncoder(w).Encode(pr)
}
