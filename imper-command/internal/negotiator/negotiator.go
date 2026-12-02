// Package negotiator (formerly HERMES router) discovers sellers, runs the x402 handshake under Directive 4 (latency
// timeout), and applies Directives 1–3 to pick a deal. Discovery is a static list from config
// (STUB: P2P discovery is TODO).
package negotiator

import (
	"context"
	"errors"
	"fmt"
	"strings"
	"sync"
	"time"

	imper "github.com/kyronaextra/sovereign-nexus/imper-command/internal"
	"github.com/kyronaextra/sovereign-nexus/imper-command/internal/config"
	"github.com/kyronaextra/sovereign-nexus/imper-command/internal/directives"
)

type Outcome string

const (
	OutcomeDeal     Outcome = "deal"
	OutcomeUnstable Outcome = "unstable" // Directive 4
	OutcomeRefused  Outcome = "refused"  // Directives 1–3 or bad terms
	OutcomeError    Outcome = "error"
	OutcomeSkipped  Outcome = "skipped_unstable"
)

type Attempt struct {
	SellerID string
	Outcome  Outcome
	Detail   string
	Latency  time.Duration
}

type Deal struct {
	Seller      config.Seller
	Requirement imper.PaymentRequirement
	Amount      uint64
}

type Want struct {
	IntentID string
	Asset    string
	MaxPrice uint64
	ChainID  uint64
	Token    string
}

var ErrNoDeal = errors.New("no acceptable seller")

type Router struct {
	cfg      config.Config
	client   *imper.Client
	cooldown time.Duration
	now      func() time.Time

	mu       sync.Mutex
	unstable map[string]time.Time
}

func New(cfg config.Config, client *imper.Client) *Router {
	return &Router{cfg: cfg, client: client, cooldown: 60 * time.Second, now: time.Now, unstable: map[string]time.Time{}}
}

func (r *Router) IsUnstable(id string) bool {
	r.mu.Lock()
	defer r.mu.Unlock()
	t, ok := r.unstable[id]
	return ok && r.now().Sub(t) < r.cooldown
}

func (r *Router) markUnstable(id string) {
	r.mu.Lock()
	r.unstable[id] = r.now()
	r.mu.Unlock()
}

// Negotiate tries sellers in order and pivots to the next (backup) one on timeout or refusal.
func (r *Router) Negotiate(ctx context.Context, w Want) (*Deal, []Attempt, error) {
	var attempts []Attempt
	for _, s := range r.cfg.Sellers {
		if r.IsUnstable(s.ID) {
			attempts = append(attempts, Attempt{SellerID: s.ID, Outcome: OutcomeSkipped})
			continue
		}
		start := r.now()
		hctx, cancel := context.WithTimeout(ctx, r.cfg.HandshakeTimeout())
		pr, err := r.client.Handshake(hctx, s.URL, w.Asset, w.IntentID, w.MaxPrice)
		timedOut := errors.Is(hctx.Err(), context.DeadlineExceeded)
		cancel()
		lat := r.now().Sub(start)
		if timedOut {
			r.markUnstable(s.ID)
			attempts = append(attempts, Attempt{s.ID, OutcomeUnstable, fmt.Sprintf("no handshake within %s", r.cfg.HandshakeTimeout()), lat})
			continue
		}
		if err != nil {
			attempts = append(attempts, Attempt{s.ID, OutcomeError, err.Error(), lat})
			continue
		}
		if err := directives.CheckPrivacy(r.cfg, pr); err != nil {
			attempts = append(attempts, Attempt{s.ID, OutcomeRefused, err.Error(), lat})
			continue
		}
		deal, why := r.pick(s, pr, w)
		if deal == nil {
			attempts = append(attempts, Attempt{s.ID, OutcomeRefused, why, lat})
			continue
		}
		attempts = append(attempts, Attempt{s.ID, OutcomeDeal, "", lat})
		return deal, attempts, nil
	}
	return nil, attempts, ErrNoDeal
}

func (r *Router) pick(s config.Seller, pr *imper.PaymentRequired, w Want) (*Deal, string) {
	var reasons []string
	for _, req := range pr.Accepts {
		if req.Scheme != imper.SchemeExact || req.ChainID != w.ChainID || !strings.EqualFold(req.Asset, w.Token) {
			reasons = append(reasons, "scheme/chain/token mismatch")
			continue
		}
		amt, err := req.Amount()
		if err != nil {
			reasons = append(reasons, "bad amount")
			continue
		}
		if err := directives.CheckPriceCeiling(r.cfg, amt, w.MaxPrice); err != nil {
			reasons = append(reasons, err.Error())
			continue
		}
		if err := directives.CheckQualityTerms(r.cfg, req); err != nil {
			reasons = append(reasons, err.Error())
			continue
		}
		return &Deal{Seller: s, Requirement: req, Amount: amt}, ""
	}
	if len(reasons) == 0 {
		reasons = append(reasons, "no payment options offered")
	}
	return nil, strings.Join(reasons, "; ")
}
