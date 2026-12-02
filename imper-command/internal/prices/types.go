// Package prices is a READ-ONLY live quote aggregator for IMPER/HERMES.
// It never places orders, signs, or moves funds. Stale or failed quotes are
// never marked live.
package prices

import "time"

// Source identifiers (stable API values).
const (
	SourceCoinbase   = "coinbase"
	SourcePolymarket = "polymarket"
	SourceRobinhood  = "robinhood"
	SourceArbitrum   = "arbitrum"
	SourceX402JANA   = "x402jana"
)

// Quote status. "ok" is the only status that may be presented as live.
const (
	StatusOK             = "ok"
	StatusStale          = "stale"
	StatusError          = "error"
	StatusUnavailable    = "unavailable"
	StatusNeedsConnector = "needs_connector"
	StatusNoMarket       = "no_market"
)

// Quote is one instrument's price (or a structured absence of a price).
type Quote struct {
	Source     string     `json:"source"`
	Symbol     string     `json:"symbol"`
	Instrument string     `json:"instrument,omitempty"`
	Price      string     `json:"price,omitempty"`
	Currency   string     `json:"currency,omitempty"`
	Bid        string     `json:"bid,omitempty"`
	Ask        string     `json:"ask,omitempty"`
	Outcomes   []Outcome  `json:"outcomes,omitempty"`
	AsOf       *time.Time `json:"as_of,omitempty"`
	FetchedAt  time.Time  `json:"fetched_at"`
	Block      string     `json:"block,omitempty"`
	Live       bool       `json:"live"`
	Stale      bool       `json:"stale"`
	Status     string     `json:"status"`
	Detail     string     `json:"detail,omitempty"`
}

// Outcome is one Polymarket (or similar) outcome price.
type Outcome struct {
	Name  string `json:"name"`
	Price string `json:"price"`
}

// SourceHealth is the latest success/failure for one upstream.
type SourceHealth struct {
	Source      string     `json:"source"`
	Status      string     `json:"status"`
	LastSuccess *time.Time `json:"last_success,omitempty"`
	LastError   string     `json:"last_error,omitempty"`
	Detail      string     `json:"detail,omitempty"`
}

// Report is the JSON body of GET /prices and GET /health.
type Report struct {
	Quotes    []Quote        `json:"quotes"`
	Health    []SourceHealth `json:"health"`
	Generated time.Time      `json:"generated_at"`
	Trading   bool           `json:"trading"` // always false
	Note      string         `json:"note,omitempty"`
}

// Query selects which quotes to return.
type Query struct {
	Symbol         string
	PolymarketSlug string
	All            bool
}

func stamp(t time.Time) *time.Time {
	if t.IsZero() {
		return nil
	}
	u := t.UTC()
	return &u
}
