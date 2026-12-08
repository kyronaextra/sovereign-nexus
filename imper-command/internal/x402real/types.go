// Package x402real implements the spec-native x402 wire format (Coinbase x402 v1):
// HTTP 402 with a PaymentRequirements body, an EIP-3009 (TransferWithAuthorization)
// buyer signature inside the X-PAYMENT header, and a facilitator that verifies and
// (when allowed) settles.
//
// Dry-run rule: settle() NEVER broadcasts on-chain unless explicitly enabled via
// configuration elsewhere and separately gated. Verification and settlement
// attempts are logged; the facilitator returns "would_have_paid".
package x402real

import (
	"encoding/json"
	"fmt"
	"math/big"
	"strings"
)

// PaymentRequirements is one acceptable way to pay, in the public x402 shape.
type PaymentRequirements struct {
	Scheme            string            `json:"scheme"` // "exact"
	Network           string            `json:"network"`
	MaxAmountRequired string            `json:"maxAmountRequired"` // token base units, decimal string
	Resource          string            `json:"resource"`
	Description       string            `json:"description,omitempty"`
	MimeType          string            `json:"mimeType,omitempty"`
	PayTo             string            `json:"payTo"`
	Asset             string            `json:"asset"`
	MaxTimeoutSeconds int               `json:"maxTimeoutSeconds"`
	Extra             map[string]string `json:"extra,omitempty"` // e.g. name/version for the EIP-712 domain
}

// PaymentRequiredBody is the 402 response body.
type PaymentRequiredBody struct {
	X402Version int                   `json:"x402Version"`
	Error       string                `json:"error,omitempty"`
	Accepts     []PaymentRequirements `json:"accepts"`
	Requires    []string              `json:"requires,omitempty"`
}

// TransferWithAuthorizationData is the EIP-3009 authorization payload
// (EIP-712 typed data "TransferWithAuthorization(address from,address to,uint256 value,uint256 validAfter,uint256 validBefore,bytes32 nonce)").
type TransferWithAuthorizationData struct {
	From        string `json:"from"`
	To          string `json:"to"`
	Value       string `json:"value"`       // decimal string, token base units
	ValidAfter  string `json:"validAfter"`  // unix seconds as decimal string
	ValidBefore string `json:"validBefore"` // unix seconds as decimal string
	Nonce       string `json:"nonce"`       // 32-byte hex, unique per payment
}

// XPayload is the decoded X-PAYMENT header for the exact/eip-3009 scheme.
type XPayload struct {
	X402Version int                          `json:"x402Version"`
	Scheme      string                       `json:"scheme"`
	Network     string                       `json:"network"`
	Payload     AuthorizationSignaturePayload `json:"payload"`
}

// AuthorizationSignaturePayload mirrors the x402 "exact" scheme payload.
type AuthorizationSignaturePayload struct {
	Signature     string                        `json:"signature"` // 0x + 65-byte r||s||v (v in {27,28})
	Authorization TransferWithAuthorizationData `json:"authorization"`
}

// Big parses a decimal string into *big.Int.
func Big(s string) (*big.Int, error) {
	v, ok := new(big.Int).SetString(strings.TrimSpace(s), 10)
	if !ok {
		return nil, fmt.Errorf("not a decimal integer: %q", s)
	}
	return v, nil
}

// DecodeXPayment parses the base64 X-PAYMENT header into XPayload.
func DecodeXPayment(b64 string) (XPayload, error) {
	var p XPayload
	if err := json.Unmarshal([]byte(b64), &p); err != nil {
		// The header arrives base64-encoded by the client.
		dec, derr := base64DecodeStrict(b64)
		if derr != nil {
			return p, fmt.Errorf("x-payment: %w", err)
		}
		if err := json.Unmarshal([]byte(dec), &p); err != nil {
			return p, fmt.Errorf("x-payment decode: %w", err)
		}
	}
	if p.Scheme != "exact" {
		return p, fmt.Errorf("unsupported scheme %q (want exact)", p.Scheme)
	}
	return p, nil
}
