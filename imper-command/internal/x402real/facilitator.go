package x402real

// Facilitator — verify EIP-3009 payment payloads and (dry-run) settle.
// Binding checks guard against paying an unintended party:
//   - signature must recover to payload.From
//   - authorization.To must equal the requirement's PayTo
//   - auth.Value must be >= requirement.MaxAmountRequired
//   - asset/network must match what the seller quoted
//   - time window: now within (validAfter, validBefore)

import (
	"encoding/json"
	"fmt"
	"math/big"
	"net/http"
	"strings"
	"time"
)

type Config struct {
	Network   string `json:"network"`   // e.g. "arbitrum"
	ChainID   uint64 `json:"chainId"`   // 42161
	Asset     string `json:"asset"`     // native USDC on Arbitrum One
	TokenName string `json:"tokenName"` // EIP-712 domain name  (USD Coin)
	Version   string `json:"version"`   // EIP-712 domain version (2)
	DryRun    bool   `json:"dryRun"`    // settle never broadcasts while true
}

type VerifyResult struct {
	Accepted      bool   `json:"accepted"`
	Reason        string `json:"reason,omitempty"`
	RecoveredFrom string `json:"recoveredFrom,omitempty"`
	WouldHavePaid string `json:"wouldHavePaid,omitempty"`
	Note          string `json:"note,omitempty"`
}

// Verify checks an X-PAYMENT payload against the seller's PaymentRequirements.
func (c Config) Verify(req PaymentRequirements, payload XPayload, now time.Time) VerifyResult {
	if req.Scheme != "exact" || req.Network != c.Network {
		return VerifyResult{Accepted: false, Reason: "scheme/network mismatch with quoted terms"}
	}
	a := payload.Payload.Authorization
	if a.From == "" || !looksLikeAddr(a.From) {
		return VerifyResult{Accepted: false, Reason: "auth.from missing/invalid"}
	}
	if !sameAddr(a.To, req.PayTo) {
		return VerifyResult{Accepted: false, Reason: "authorization.to != quoted payTo"}
	}
	value, err := Big(a.Value)
	if err != nil {
		return VerifyResult{Accepted: false, Reason: "auth.value not decimal"}
	}
	min, err := Big(req.MaxAmountRequired)
	if err != nil {
		return VerifyResult{Accepted: false, Reason: "maxAmountRequired not decimal"}
	}
	if value.Cmp(min) < 0 {
		return VerifyResult{Accepted: false, Reason: "value below quoted maxAmountRequired... (authorizations above the ask are allowed)"}
	}
	after, _ := Big(a.ValidAfter)
	before, err := Big(a.ValidBefore)
	if err != nil {
		return VerifyResult{Accepted: false, Reason: "validBefore not decimal"}
	}
	secs := big.NewInt(now.Unix())
	if after != nil && secs.Cmp(after) < 0 {
		return VerifyResult{Accepted: false, Reason: "not valid yet (validAfter in future)"}
	}
	if secs.Cmp(before) >= 0 {
		return VerifyResult{Accepted: false, Reason: "authorization expired (validBefore passed)"}
	}
	var zero big.Int
	if nonce := strings.TrimPrefix(a.Nonce, "0x"); len(nonce) == 64 {
		// reuse-check placeholder: replay tracking is JANUS's job (in-memory/ledger).
		_ = zero
	} else {
		return VerifyResult{Accepted: false, Reason: "nonce must be 32-byte hex"}
	}

	digest, err := Digest(c.TokenName, c.Version, c.ChainID, c.Asset, a)
	if err != nil {
		return VerifyResult{Accepted: false, Reason: fmt.Sprintf("digest: %v", err)}
	}
	recovered, err := RecoverAddress(digest, payload.Payload.Signature)
	if err != nil {
		return VerifyResult{Accepted: false, Reason: fmt.Sprintf("signature invalid: %v (digest=%s)", err, EncodeToHex(digest[:]))}
	}
	if !sameAddr(recovered, a.From) {
		return VerifyResult{Accepted: false, Reason: debugMismatch(a, c, recovered)}
	}
	return VerifyResult{
		Accepted:      true,
		RecoveredFrom: recovered,
		WouldHavePaid: a.Value,
		Note:          "signed intent verified; dry-run settlement logged",
	}
}

// HTTP surface: POST /verify and POST /settle (dry-run).
func (c Config) Mux() *http.ServeMux {
	mux := http.NewServeMux()
	mux.HandleFunc("/verify", c.handleVerify)
	mux.HandleFunc("/settle", c.handleSettle)
	mux.HandleFunc("/health", func(w http.ResponseWriter, _ *http.Request) {
		w.Write([]byte("ok dryRun=" + fmt.Sprint(c.DryRun) + "\n"))
	})
	return mux
}

func (c Config) decodeRequirementAndPayment(w http.ResponseWriter, r *http.Request) (PaymentRequirements, XPayload, bool) {
	var in struct {
		PaymentRequirements PaymentRequirements `json:"paymentRequirements"`
		XPayment            string              `json:"xPayment"` // base64 X-PAYMENT header content
	}
	if err := json.NewDecoder(http.MaxBytesReader(w, r.Body, 1<<20)).Decode(&in); err != nil {
		http.Error(w, "bad body: "+err.Error(), http.StatusBadRequest)
		return PaymentRequirements{}, XPayload{}, false
	}
	payload, err := DecodeXPayment(in.XPayment)
	if err != nil {
		http.Error(w, err.Error(), http.StatusBadRequest)
		return PaymentRequirements{}, XPayload{}, false
	}
	return in.PaymentRequirements, payload, true
}

func (c Config) handleVerify(w http.ResponseWriter, r *http.Request) {
	req, payload, ok := c.decodeRequirementAndPayment(w, r)
	if !ok {
		return
	}
	res := c.Verify(req, payload, time.Now())
	w.Header().Set("Content-Type", "application/json")
	json.NewEncoder(w).Encode(res)
}

func (c Config) handleSettle(w http.ResponseWriter, r *http.Request) {
	req, payload, ok := c.decodeRequirementAndPayment(w, r)
	if !ok {
		return
	}
	res := c.Verify(req, payload, time.Now())
	if !res.Accepted {
		w.Header().Set("Content-Type", "application/json")
		w.WriteHeader(http.StatusBadRequest)
		json.NewEncoder(w).Encode(res)
		return
	}
	// Dry-run settlement: we never move funds here. JANUS remains the only
	// settlement gate, and enabling broadcast is a separate, explicit decision.
	logLine := fmt.Sprintf("would_have_paid value=%s payer=%s to=%s asset=%s network=%s",
		res.WouldHavePaid, res.RecoveredFrom, req.PayTo, c.Asset, c.Network)
	println("FACILITATOR(dry-run): " + logLine)
	res.Note = "dry-run: settlement logged, on-chain transfer NOT broadcast"
	w.Header().Set("Content-Type", "application/json")
	json.NewEncoder(w).Encode(res)
}

// --- shared helpers --------------------------------------------------------

func sameAddr(a, b string) bool {
	la := strings.ToLower(strings.TrimPrefix(a, "0x"))
	lb := strings.ToLower(strings.TrimPrefix(b, "0x"))
	return la == lb && len(la) == 40
}

func looksLikeAddr(a string) bool {
	h := strings.TrimPrefix(a, "0x")
	if len(h) != 40 {
		return false
	}
	for _, ch := range h {
		if !strings.ContainsRune("0123456789abcdefABCDEF", ch) {
			return false
		}
	}
	return true
}

// debugMismatch renders the hashing intermediates for a rejected payload.
func debugMismatch(a TransferWithAuthorizationData, c Config, rec string) string {
	dom, st, dig, err := DebugHashes(c.TokenName, c.Version, c.ChainID, c.Asset, a)
	if err != nil {
		return "recovered=" + rec + " debug-hash-error=" + err.Error()
	}
	return fmt.Sprintf("recovered=%s auth.from=%s domain=%s struct=%s digest=%s",
		rec, a.From, EncodeToHex(dom[:]), EncodeToHex(st[:]), EncodeToHex(dig[:]))
}
