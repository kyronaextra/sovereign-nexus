package imper

// routing.go — Venice.ai ZK-routing interface (brief §2: "ZK-routing via Venice.ai" and
// "Ghost-Grade identity masking").
//
// *** NOT IMPLEMENTED. STUB INTERFACE ONLY. ***
// No Venice.ai API is called anywhere in this repo, no ZK proof is produced, and no traffic is
// masked. VeniceZKRouter always returns ErrZKRoutingNotImplemented. Today IMPER talks to sellers
// directly over HTTP (internal/negotiator), applying only the Privacy Directive (it never sends
// identity, keys or wallet). See docs/ZK-ROADMAP.md.

import (
	"context"
	"errors"
)

// ErrZKRoutingNotImplemented is returned by every VeniceZKRouter method.
var ErrZKRoutingNotImplemented = errors.New("imper: Venice.ai ZK routing is NOT IMPLEMENTED (stub)")

// RouteRequest is what IMPER would hand to a privacy router: where to go and what to send.
// It must never contain user identity, API keys, or the payer's private key.
type RouteRequest struct {
	SellerURL string
	Method    string
	Path      string
	Headers   map[string]string
	Body      []byte
}

// RouteResult is what a privacy router would return, plus (in future) a proof that routing
// happened without leaking the origin.
type RouteResult struct {
	Status int
	Body   []byte
	Proof  []byte // future: ZK / attestation bytes. Always empty today.
}

// ZKRouter is the seam where Venice.ai ZK routing will plug in.
type ZKRouter interface {
	Route(ctx context.Context, req RouteRequest) (RouteResult, error)
	Name() string
	Implemented() bool
}

// VeniceZKRouter is the planned Venice.ai integration. NOT IMPLEMENTED.
type VeniceZKRouter struct {
	// APIKeyEnv names the env var that would hold a Venice API key. Never put the key itself here.
	APIKeyEnv string
}

func (VeniceZKRouter) Route(context.Context, RouteRequest) (RouteResult, error) {
	return RouteResult{}, ErrZKRoutingNotImplemented
}
func (VeniceZKRouter) Name() string      { return "venice-zk (NOT IMPLEMENTED)" }
func (VeniceZKRouter) Implemented() bool { return false }
