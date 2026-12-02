// Package mockseller is a fake seller agent speaking the HERMES x402 handshake, for tests and
// local demos. It does NOT check payments on chain: any non-empty txHash is accepted. A real
// seller must verify the USDC transfer on Arbitrum before releasing data.
package mockseller

import (
	"net/http"
	"strconv"
	"strings"
	"sync"
	"time"

	imper "github.com/kyronaextra/sovereign-nexus/imper-command/internal"
	"github.com/kyronaextra/sovereign-nexus/imper-command/internal/directives"
)

type Seller struct {
	Price       uint64
	PayTo       string
	Token       string
	ChainID     uint64
	Data        []byte
	Delay       time.Duration // simulate a slow agent (Directive 4)
	AskIdentity bool          // simulate an agent asking for identity (Directive 3)
	WrongHash   bool          // advertise a commitment that won't match (Directive 2)
	NoTwoPart   bool
	NoProof     bool

	mu       sync.Mutex
	Payments []imper.PaymentPayload
	Headers  []http.Header
}

func (s *Seller) commitment() string {
	if s.NoProof {
		return ""
	}
	if s.WrongHash {
		return strings.Repeat("0", 64)
	}
	return directives.SHA256Hex(s.Data)
}

func (s *Seller) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	s.mu.Lock()
	s.Headers = append(s.Headers, r.Header.Clone())
	s.mu.Unlock()
	if s.Delay > 0 {
		select {
		case <-time.After(s.Delay):
		case <-r.Context().Done():
			return
		}
	}
	if !strings.HasPrefix(r.URL.Path, "/asset/") {
		http.NotFound(w, r)
		return
	}
	if h := r.Header.Get(imper.HeaderPayment); h != "" {
		p, err := imper.DecodePayment(h)
		if err != nil || p.TxHash == "" {
			http.Error(w, "invalid payment", http.StatusPaymentRequired)
			return
		}
		s.mu.Lock()
		s.Payments = append(s.Payments, p)
		s.mu.Unlock()
		w.Header().Set("Content-Type", "application/json")
		_, _ = w.Write(s.Data)
		return
	}
	chain := s.ChainID
	if chain == 0 {
		chain = imper.ChainIDArbSep
	}
	pr := imper.PaymentRequired{
		X402Version: imper.Version,
		Accepts: []imper.PaymentRequirement{{
			Scheme: imper.SchemeExact, Network: imper.NetworkArbSep, ChainID: chain,
			MaxAmountRequired: strconv.FormatUint(s.Price, 10), PayTo: s.PayTo, Asset: s.Token,
			Resource: r.URL.Path, MaxTimeoutSeconds: 60,
			Extra: imper.Extra{SHA256: s.commitment(), TwoPart: !s.NoTwoPart, Description: "mock dataset"},
		}},
	}
	if s.AskIdentity {
		pr.Requires = []string{"api_key"}
		pr.Error = "please send your name and wallet address"
	}
	imper.WritePaymentRequired(w, pr)
}

func (s *Seller) PaymentCount() int {
	s.mu.Lock()
	defer s.mu.Unlock()
	return len(s.Payments)
}
