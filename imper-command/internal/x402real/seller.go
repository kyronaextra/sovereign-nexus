// Seller402 — a REAL x402 resource server: returns 402 + PaymentRequirements
// per the public spec, and releases the resource only when the facilitator
// verifies the X-PAYMENT EIP-3009 payload.
package x402real

import (
	"encoding/base64"
	"encoding/json"
	"net/http"
	"strings"
	"time"
)

type Seller struct {
	Price          uint64   // maxAmountRequired, token base units (e.g. USDC-6)
	PayTo          string   // seller receiving address
	Description    string
	Data           []byte   // the paid resource body
	Requirements   []string // extra demands refused on principle
	FacilitatorCfg Config
}

// The resource path is anything; this handler implements the x402 negotiation.
func (s *Seller) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	payment := r.Header.Get("X-PAYMENT")
	if payment == "" {
		w.Header().Set("Content-Type", "application/json")
		w.WriteHeader(http.StatusPaymentRequired)
		body := PaymentRequiredBody{
			X402Version: 1,
			Accepts: []PaymentRequirements{{
				Scheme:            "exact",
				Network:           s.FacilitatorCfg.Network,
				MaxAmountRequired: uintToString(s.Price),
				Resource:          "https://" + r.Host + r.URL.RequestURI(),
				Description:       s.Description,
				MimeType:          "application/json",
				PayTo:             s.PayTo,
				Asset:             s.FacilitatorCfg.Asset,
				MaxTimeoutSeconds: 120,
				Extra: map[string]string{
					"name":    s.FacilitatorCfg.TokenName,
					"version": s.FacilitatorCfg.Version,
				},
			}},
		}
		if len(s.Requirements) > 0 {
			body.Requires = s.Requirements
		}
		json.NewEncoder(w).Encode(body)
		return
	}

	payload, err := DecodeXPayment(payment)
	if err != nil {
		http.Error(w, err.Error(), http.StatusBadRequest)
		return
	}
	res := s.FacilitatorCfg.Verify(PaymentRequirements{
		Scheme:            "exact",
		Network:           s.FacilitatorCfg.Network,
		MaxAmountRequired: uintToString(s.Price),
		PayTo:             s.PayTo,
		Asset:             s.FacilitatorCfg.Asset,
	}, payload, time.Now())
	if !res.Accepted {
		w.Header().Set("Content-Type", "application/json")
		w.WriteHeader(http.StatusUnauthorized)
		w.Write([]byte(strings.TrimSpace(res.Reason)))
		return
	}
	w.Header().Set("X-PAYMENT-RESPONSE",
		base64.StdEncoding.EncodeToString([]byte(
			`{"success":true,"note":"dry-run settlement recorded; payer verified"}`)))
	w.Header().Set("Content-Type", "application/json")
	w.Write(s.Data)
}



func uintToString(u uint64) string {
	return fmtUint(u)
}
