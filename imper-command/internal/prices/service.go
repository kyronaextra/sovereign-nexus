package prices

import (
	"context"
	"fmt"
	"net/http"
	"strings"
	"sync"
	"time"
)

type cacheEntry struct {
	quote    Quote
	storedAt time.Time
}

// Service aggregates read-only quotes and tracks per-source health.
type Service struct {
	cfg    Config
	client *http.Client
	now    func() time.Time
	ttl    time.Duration

	mu        sync.Mutex
	cache     map[string]cacheEntry
	health    map[string]SourceHealth
	polyLists map[string]polyList
}

// New builds a Service. The HTTP client and clock come from cfg when set.
func New(cfg Config) *Service {
	if cfg.CacheTTL <= 0 {
		cfg.CacheTTL = DefaultTTL
	}
	if cfg.Timeout <= 0 {
		cfg.Timeout = DefaultTimeout
	}
	if cfg.CoinbaseBase == "" {
		cfg.CoinbaseBase = DefaultCoinbaseExchange
	}
	if cfg.CoinbaseSpot == "" {
		cfg.CoinbaseSpot = DefaultCoinbaseSpot
	}
	if cfg.PolymarketBase == "" {
		cfg.PolymarketBase = DefaultPolymarketGamma
	}
	if cfg.ArbRPC == "" {
		cfg.ArbRPC = DefaultArbOneRPC
	}
	client := cfg.HTTP
	if client == nil {
		client = &http.Client{Timeout: cfg.Timeout}
	} else if client.Timeout == 0 {
		c := *client
		c.Timeout = cfg.Timeout
		client = &c
	}
	now := cfg.Now
	if now == nil {
		now = time.Now
	}
	s := &Service{
		cfg:    cfg,
		client: client,
		now:    now,
		ttl:    cfg.CacheTTL,
		cache:  map[string]cacheEntry{},
		health: map[string]SourceHealth{},
	}
	// Robinhood is known-unavailable at startup; never looks like a live feed.
	s.health[SourceRobinhood] = robinhoodHealth()
	s.health[SourceX402JANA] = SourceHealth{
		Source: SourceX402JANA,
		Status: StatusNoMarket,
		Detail: "x402JANA is an Arbitrum Sepolia test token with no market price",
	}
	return s
}

// Quotes fetches (or serves from cache) the requested instruments.
func (s *Service) Quotes(ctx context.Context, q Query) Report {
	var quotes []Quote
	switch {
	case q.PolymarketSlug != "":
		quotes = append(quotes, s.polymarketBySlug(ctx, q.PolymarketSlug)...)
	case q.Symbol != "":
		quotes = s.bySymbol(ctx, q.Symbol)
	default:
		quotes = s.all(ctx)
	}
	return Report{
		Quotes:    quotes,
		Health:    s.Health(),
		Generated: s.now().UTC(),
		Trading:   false,
		Note:      "read-only quotes; no trading; stale or failed prices are never live",
	}
}

func (s *Service) all(ctx context.Context) []Quote {
	var (
		mu  sync.Mutex
		out []Quote
		wg  sync.WaitGroup
		add = func(qs ...Quote) { mu.Lock(); out = append(out, qs...); mu.Unlock() }
	)
	wg.Add(4)
	go func() { defer wg.Done(); add(s.coinbaseAll(ctx)...) }()
	go func() { defer wg.Done(); add(s.polymarketTop(ctx)...) }()
	go func() { defer wg.Done(); add(s.arbitrumWETH(ctx), s.x402janaNote()) }()
	go func() { defer wg.Done(); add(s.robinhoodQuote()) }()
	wg.Wait()
	return orderQuotes(out)
}

func (s *Service) bySymbol(ctx context.Context, raw string) []Quote {
	sym := normalizeSymbol(raw)
	if sym == "" {
		return []Quote{{
			Source:    "gateway",
			Symbol:    raw,
			FetchedAt: s.now().UTC(),
			Status:    StatusError,
			Detail:    "unknown symbol; try ETH, BTC, USDC, SOL, JITOSOL, VVV, WETH, x402JANA, or polymarket <slug>",
		}}
	}
	if isCoinbasePair(sym) {
		out := []Quote{s.coinbasePair(ctx, sym)}
		if sym == "ETH-USD" {
			out = append(out, s.arbitrumWETH(ctx))
		}
		return out
	}
	switch sym {
	case "WETH-USDC":
		return []Quote{s.arbitrumWETH(ctx)}
	case "X402JANA":
		return []Quote{s.x402janaNote()}
	case "ROBINHOOD":
		return []Quote{s.robinhoodQuote()}
	default:
		return []Quote{{
			Source:    "gateway",
			Symbol:    raw,
			FetchedAt: s.now().UTC(),
			Status:    StatusError,
			Detail:    "unknown symbol; try ETH, BTC, USDC, SOL, JITOSOL, VVV, WETH, x402JANA, or polymarket <slug>",
		}}
	}
}

func isCoinbasePair(sym string) bool {
	for _, p := range CoinbasePairs {
		if p == sym {
			return true
		}
	}
	return false
}

func normalizeSymbol(raw string) string {
	s := strings.ToUpper(strings.TrimSpace(raw))
	s = strings.ReplaceAll(s, "/", "-")
	s = strings.ReplaceAll(s, "_", "-")
	switch s {
	case "ETH", "ETHUSD", "ETH-USD", "ETHEREUM":
		return "ETH-USD"
	case "BTC", "BTCUSD", "BTC-USD", "XBT", "BITCOIN":
		return "BTC-USD"
	case "USDC", "USDCUSD", "USDC-USD":
		return "USDC-USD"
	case "SOL", "SOLUSD", "SOL-USD", "SOLANA":
		return "SOL-USD"
	case "JITOSOL", "JITOSOL-USD", "JITOSOLUSD":
		return "JITOSOL-USD"
	case "VVV", "VVV-USD", "VVVUSD":
		return "VVV-USD"
	case "WETH", "WETH-USD", "WETH-USDC", "WETHUSDC":
		return "WETH-USDC"
	case "JANA", "X402JANA", "X402-JANA":
		return "X402JANA"
	case "ROBINHOOD", "HOOD":
		return "ROBINHOOD"
	default:
		return ""
	}
}

func orderQuotes(in []Quote) []Quote {
	rank := map[string]int{
		SourceCoinbase: 0, SourceArbitrum: 1, SourceX402JANA: 2,
		SourcePolymarket: 3, SourceRobinhood: 4,
	}
	out := append([]Quote(nil), in...)
	for i := 0; i < len(out); i++ {
		for j := i + 1; j < len(out); j++ {
			if rank[out[j].Source] < rank[out[i].Source] {
				out[i], out[j] = out[j], out[i]
			}
		}
	}
	return out
}

func (s *Service) getOrFetch(ctx context.Context, key, source, symbol string, fetch func(context.Context) (Quote, error)) Quote {
	now := s.now()
	s.mu.Lock()
	ent, hit := s.cache[key]
	fresh := hit && now.Sub(ent.storedAt) < s.ttl
	s.mu.Unlock()
	if fresh {
		q := ent.quote
		q.Live = true
		q.Stale = false
		q.Status = StatusOK
		return q
	}
	q, err := fetch(ctx)
	if err != nil {
		s.noteErr(source, err)
		if hit {
			stale := ent.quote
			stale.Live = false
			stale.Stale = true
			stale.Status = StatusStale
			stale.FetchedAt = now.UTC()
			stale.Detail = fmt.Sprintf("STALE, not live: refresh failed (%s); last successful quote at %s",
				briefErr(err), ent.quote.FetchedAt.UTC().Format(time.RFC3339))
			return stale
		}
		return Quote{
			Source:    source,
			Symbol:    symbol,
			FetchedAt: now.UTC(),
			Live:      false,
			Stale:     false,
			Status:    StatusError,
			Detail:    "unavailable: " + briefErr(err),
		}
	}
	if q.Status == "" {
		q.Status = StatusOK
	}
	// Only cache and call live a successful, non-placeholder price.
	if q.Status == StatusOK {
		q.Live = true
		q.Stale = false
		if q.FetchedAt.IsZero() {
			q.FetchedAt = now.UTC()
		}
		s.mu.Lock()
		s.cache[key] = cacheEntry{quote: q, storedAt: now}
		s.mu.Unlock()
		s.noteOK(source)
	} else {
		q.Live = false
		q.Stale = false
	}
	return q
}

func (s *Service) noteOK(source string) {
	now := s.now().UTC()
	s.mu.Lock()
	defer s.mu.Unlock()
	h := s.health[source]
	h.Source = source
	h.Status = StatusOK
	h.LastSuccess = &now
	h.LastError = ""
	s.health[source] = h
}

func (s *Service) noteErr(source string, err error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	h := s.health[source]
	h.Source = source
	if h.Status != StatusOK && h.Status != StatusStale {
		h.Status = StatusError
	} else {
		h.Status = StatusError
	}
	h.LastError = briefErr(err)
	s.health[source] = h
}

// Health returns a stable-order snapshot of per-source status.
func (s *Service) Health() []SourceHealth {
	s.mu.Lock()
	defer s.mu.Unlock()
	order := []string{SourceCoinbase, SourcePolymarket, SourceArbitrum, SourceX402JANA, SourceRobinhood}
	out := make([]SourceHealth, 0, len(order))
	for _, id := range order {
		h, ok := s.health[id]
		if !ok {
			h = SourceHealth{Source: id, Status: "unknown", Detail: "not fetched yet"}
		}
		out = append(out, h)
	}
	return out
}

func briefErr(err error) string {
	if err == nil {
		return ""
	}
	msg := err.Error()
	// Never echo a full URL (it may carry an API key in the path).
	if i := strings.Index(msg, "://"); i >= 0 {
		return "upstream request failed"
	}
	if len(msg) > 160 {
		return msg[:160]
	}
	return msg
}
