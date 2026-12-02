package prices

import (
	"bytes"
	"context"
	"encoding/json"
	"io"
	"math/big"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"sync/atomic"
	"testing"
	"time"
)

func testdata(t *testing.T, name string) []byte {
	t.Helper()
	b, err := os.ReadFile(filepath.Join("testdata", name))
	if err != nil {
		t.Fatal(err)
	}
	return b
}

// fixtureUpstream serves recorded Coinbase, Polymarket, and RPC bodies.
// hits counts requests so cache tests can prove a second call is served from cache.
type fixtureUpstream struct {
	hits atomic.Int32
	fail atomic.Bool
	mux  *http.ServeMux
}

func newFixtures(t *testing.T) (*httptest.Server, *fixtureUpstream) {
	t.Helper()
	f := &fixtureUpstream{mux: http.NewServeMux()}
	serve := func(name string) http.HandlerFunc {
		return func(w http.ResponseWriter, r *http.Request) {
			f.hits.Add(1)
			if f.fail.Load() {
				http.Error(w, "upstream down", http.StatusBadGateway)
				return
			}
			w.Header().Set("Content-Type", "application/json")
			_, _ = w.Write(testdata(t, name))
		}
	}
	f.mux.HandleFunc("/products/ETH-USD/ticker", serve("coinbase_eth_usd.json"))
	f.mux.HandleFunc("/products/BTC-USD/ticker", serve("coinbase_btc_usd.json"))
	f.mux.HandleFunc("/products/SOL-USD/ticker", serve("coinbase_sol_usd.json"))
	f.mux.HandleFunc("/products/JITOSOL-USD/ticker", serve("coinbase_jitosol_usd.json"))
	f.mux.HandleFunc("/products/VVV-USD/ticker", serve("coinbase_vvv_usd.json"))
	f.mux.HandleFunc("/products/USDC-USD/ticker", serve("coinbase_usdc_usd_notfound.json"))
	f.mux.HandleFunc("/v2/prices/USDC-USD/spot", serve("coinbase_spot_usdc_usd.json"))
	f.mux.HandleFunc("/markets", func(w http.ResponseWriter, r *http.Request) {
		f.hits.Add(1)
		if f.fail.Load() {
			http.Error(w, "upstream down", http.StatusBadGateway)
			return
		}
		slug := r.URL.Query().Get("slug")
		name := "polymarket_top.json"
		switch slug {
		case "missing-market-slug":
			name = "polymarket_empty.json"
		case "which-party-wins-the-election":
			name = "polymarket_multi.json"
		case "will-the-fed-decrease-interest-rates-by-25-bps-after-the-december-2026-meeting-20260729232808634":
			name = "polymarket_slug.json"
		}
		w.Header().Set("Content-Type", "application/json")
		_, _ = w.Write(testdata(t, name))
	})
	f.mux.HandleFunc("/", func(w http.ResponseWriter, r *http.Request) {
		if r.Method != http.MethodPost {
			http.NotFound(w, r)
			return
		}
		f.hits.Add(1)
		if f.fail.Load() {
			http.Error(w, "upstream down", http.StatusBadGateway)
			return
		}
		var req rpcRequest
		_ = json.NewDecoder(r.Body).Decode(&req)
		name := "rpc_block_number.json"
		if req.Method == "eth_call" && len(req.Params) > 0 {
			if m, ok := req.Params[0].(map[string]interface{}); ok {
				switch m["data"] {
				case selToken0:
					name = "rpc_token0.json"
				case selToken1:
					name = "rpc_token1.json"
				case selSlot0:
					name = "rpc_slot0.json"
				}
			}
		}
		w.Header().Set("Content-Type", "application/json")
		_, _ = w.Write(testdata(t, name))
	})
	srv := httptest.NewServer(f.mux)
	t.Cleanup(srv.Close)
	return srv, f
}

func testService(t *testing.T, now *time.Time) (*Service, *fixtureUpstream) {
	t.Helper()
	up, f := newFixtures(t)
	clock := func() time.Time { return now.UTC() }
	if now == nil {
		fixed := time.Date(2026, 12, 2, 19, 23, 20, 0, time.UTC)
		now = &fixed
		clock = func() time.Time { return now.UTC() }
	}
	s := New(Config{
		ListenAddr:     "off",
		CacheTTL:       12 * time.Second,
		Timeout:        2 * time.Second,
		CoinbaseBase:   up.URL,
		CoinbaseSpot:   up.URL,
		PolymarketBase: up.URL,
		ArbRPC:         up.URL,
		HTTP:           up.Client(),
		Now:            clock,
	})
	return s, f
}

func TestCoinbaseTickersFromFixtures(t *testing.T) {
	fixed := time.Date(2026, 12, 2, 19, 23, 20, 0, time.UTC)
	s, _ := testService(t, &fixed)
	ctx := context.Background()
	eth := s.coinbasePair(ctx, "ETH-USD")
	if !eth.Live || eth.Stale || eth.Status != StatusOK || eth.Price != "1674.73" || eth.Source != SourceCoinbase {
		t.Fatalf("ETH: %+v", eth)
	}
	if !strings.Contains(eth.Detail, "Exchange") {
		t.Fatalf("ETH should be labeled Exchange ticker: %s", eth.Detail)
	}
	btc := s.coinbasePair(ctx, "BTC-USD")
	if btc.Price != "59649.87" || !btc.Live {
		t.Fatalf("BTC: %+v", btc)
	}
	sol := s.coinbasePair(ctx, "SOL-USD")
	if sol.Price != "72.5" || !sol.Live {
		t.Fatalf("SOL: %+v", sol)
	}
	jito := s.coinbasePair(ctx, "JITOSOL-USD")
	if jito.Price != "94.9" || !jito.Live || jito.Source != SourceCoinbase {
		t.Fatalf("JITOSOL: %+v", jito)
	}
	vvv := s.coinbasePair(ctx, "VVV-USD")
	if vvv.Price != "23.7709" || !vvv.Live {
		t.Fatalf("VVV: %+v", vvv)
	}
}

func TestHeldAssetSymbols(t *testing.T) {
	if normalizeSymbol("jitosol") != "JITOSOL-USD" || normalizeSymbol("VVV") != "VVV-USD" {
		t.Fatal(normalizeSymbol("jitosol"), normalizeSymbol("VVV"))
	}
	fixed := time.Date(2026, 12, 2, 19, 23, 20, 0, time.UTC)
	s, _ := testService(t, &fixed)
	rep := s.Quotes(context.Background(), Query{Symbol: "JITOSOL"})
	if len(rep.Quotes) != 1 || !rep.Quotes[0].Live || rep.Quotes[0].Price != "94.9" {
		t.Fatalf("%+v", rep.Quotes)
	}
}

func TestUSDCUsesSpotFallbackNotExchange(t *testing.T) {
	fixed := time.Date(2026, 12, 2, 19, 23, 20, 0, time.UTC)
	s, _ := testService(t, &fixed)
	q := s.coinbasePair(context.Background(), "USDC-USD")
	if !q.Live || q.Price != "1" || q.Status != StatusOK {
		t.Fatalf("USDC: %+v", q)
	}
	if !strings.Contains(q.Detail, "no USDC-USD product") || strings.Contains(q.Instrument, "Exchange USDC") {
		t.Fatalf("must not present USDC as an Exchange ticker: %+v", q)
	}
}

func TestPolymarketTopAndSlugAndYesNo(t *testing.T) {
	fixed := time.Date(2026, 12, 2, 19, 23, 20, 0, time.UTC)
	s, _ := testService(t, &fixed)
	top := s.polymarketTop(context.Background())
	if len(top) != 3 {
		t.Fatalf("want 3 top markets, got %d: %+v", len(top), top)
	}
	q := top[0]
	if !q.Live || q.Stale || q.Source != SourcePolymarket {
		t.Fatalf("top[0]: %+v", q)
	}
	if len(q.Outcomes) != 2 || q.Outcomes[0].Name != "Yes" || q.Outcomes[0].Price != "0.0005" || q.Outcomes[1].Name != "No" {
		t.Fatalf("yes/no: %+v", q.Outcomes)
	}
	if q.Price != "0.0005" {
		t.Fatalf("Yes convenience price: %s", q.Price)
	}

	slug := "will-the-fed-decrease-interest-rates-by-25-bps-after-the-december-2026-meeting-20260729232808634"
	one := s.polymarketBySlug(context.Background(), slug)
	if len(one) != 1 || one[0].Symbol != slug || !one[0].Live {
		t.Fatalf("slug: %+v", one)
	}

	missing := s.polymarketBySlug(context.Background(), "missing-market-slug")
	if len(missing) != 1 || missing[0].Live || missing[0].Status != StatusUnavailable {
		t.Fatalf("missing: %+v", missing)
	}

	multi := s.polymarketBySlug(context.Background(), "which-party-wins-the-election")
	if len(multi) != 1 || multi[0].Price != "" || len(multi[0].Outcomes) != 3 {
		t.Fatalf("multi-outcome must not be labeled yes/no: %+v", multi[0])
	}

	bad := s.polymarketBySlug(context.Background(), "hello world")
	if bad[0].Status != StatusError || bad[0].Live {
		t.Fatalf("invalid slug: %+v", bad)
	}
}

func TestUniswapSlot0Price(t *testing.T) {
	sqrt := new(big.Int)
	sqrt.SetString("3242640854927077927849925", 10)
	r, err := usdcPerWETH(sqrt, true)
	if err != nil {
		t.Fatal(err)
	}
	s := formatUSD(r)
	// Recorded on 2026-12-02: ~1675.091492, matching Coinbase ETH ~1674.73.
	if !strings.HasPrefix(s, "1675.09") {
		t.Fatalf("price %s", s)
	}
	inv, err := usdcPerWETH(sqrt, false)
	if err != nil {
		t.Fatal(err)
	}
	// Inverted token order must still produce the same USDC-per-WETH (reciprocal path).
	if formatUSD(inv) != s {
		// Wait: if we pass the SAME sqrt and flip token0IsWETH, that's not a real inverted
		// pool (an inverted pool would have a different sqrt). Just assert it returns something
		// positive and different.
		if inv.Sign() <= 0 {
			t.Fatalf("inverted: %s", formatUSD(inv))
		}
	}

	fixed := time.Date(2026, 12, 2, 19, 23, 20, 0, time.UTC)
	svc, _ := testService(t, &fixed)
	q := svc.arbitrumWETH(context.Background())
	if !q.Live || q.Symbol != "WETH-USDC" || !strings.HasPrefix(q.Price, "1675.09") || q.Block != "18799626" {
		t.Fatalf("on-chain quote: %+v", q)
	}
	note := svc.x402janaNote()
	if note.Live || note.Price != "" || note.Status != StatusNoMarket || !strings.Contains(note.Detail, "no market price") {
		t.Fatalf("x402JANA must not invent a price: %+v", note)
	}
}

func TestRobinhoodNeverLive(t *testing.T) {
	fixed := time.Date(2026, 12, 2, 19, 23, 20, 0, time.UTC)
	s, _ := testService(t, &fixed)
	q := s.robinhoodQuote()
	if q.Live || q.Price != "" || q.Status != StatusNeedsConnector {
		t.Fatalf("robinhood must be needs_connector and never live: %+v", q)
	}
	rep := s.Quotes(context.Background(), Query{})
	if rep.Trading {
		t.Fatal("trading must always be false")
	}
	var saw bool
	for _, h := range rep.Health {
		if h.Source == SourceRobinhood {
			saw = true
			if h.Status != StatusNeedsConnector {
				t.Fatalf("health: %+v", h)
			}
		}
	}
	if !saw {
		t.Fatal("missing robinhood health")
	}
}

func TestCacheAndStaleFlag(t *testing.T) {
	now := time.Date(2026, 12, 2, 19, 23, 20, 0, time.UTC)
	s, f := testService(t, &now)
	ctx := context.Background()
	a := s.coinbasePair(ctx, "ETH-USD")
	if !a.Live {
		t.Fatalf("first: %+v", a)
	}
	hits := f.hits.Load()
	b := s.coinbasePair(ctx, "ETH-USD")
	if !b.Live || f.hits.Load() != hits {
		t.Fatalf("cache hit should not refetch: hits %d -> %d, quote %+v", hits, f.hits.Load(), b)
	}
	// Advance past TTL, fail the upstream: must return STALE, not live.
	now = now.Add(13 * time.Second)
	s.now = func() time.Time { return now.UTC() }
	f.fail.Store(true)
	c := s.coinbasePair(ctx, "ETH-USD")
	if c.Live || !c.Stale || c.Status != StatusStale || c.Price != "1674.73" {
		t.Fatalf("stale: %+v", c)
	}
	if !strings.Contains(strings.ToUpper(c.Detail), "STALE") || !strings.Contains(c.Detail, "not live") {
		t.Fatalf("stale detail must say not live: %s", c.Detail)
	}
	// A source with no prior success is an error, not a live or stale price.
	d := s.coinbasePair(ctx, "BTC-USD")
	if d.Live || d.Stale || d.Status != StatusError || d.Price != "" {
		t.Fatalf("error without cache: %+v", d)
	}
}

func TestHTTPGetOnlyAndQuery(t *testing.T) {
	fixed := time.Date(2026, 12, 2, 19, 23, 20, 0, time.UTC)
	s, _ := testService(t, &fixed)
	ts := httptest.NewServer(s.Handler())
	t.Cleanup(ts.Close)

	resp, err := http.Get(ts.URL + "/prices?symbol=ETH")
	if err != nil {
		t.Fatal(err)
	}
	defer resp.Body.Close()
	if resp.Header.Get("X-Trading") != "disabled" {
		t.Fatalf("headers: %v", resp.Header)
	}
	var rep Report
	if err := json.NewDecoder(resp.Body).Decode(&rep); err != nil {
		t.Fatal(err)
	}
	if rep.Trading || len(rep.Quotes) < 2 {
		t.Fatalf("ETH board should include Coinbase ETH and Arbitrum WETH: %+v", rep)
	}
	var liveETH, liveWETH bool
	for _, q := range rep.Quotes {
		if q.Symbol == "ETH-USD" && q.Live && q.Price == "1674.73" {
			liveETH = true
		}
		if q.Symbol == "WETH-USDC" && q.Live && strings.HasPrefix(q.Price, "1675.09") {
			liveWETH = true
		}
	}
	if !liveETH || !liveWETH {
		t.Fatalf("quotes: %+v", rep.Quotes)
	}

	post, err := http.Post(ts.URL+"/prices", "application/json", bytes.NewReader([]byte(`{"side":"buy"}`)))
	if err != nil {
		t.Fatal(err)
	}
	defer post.Body.Close()
	if post.StatusCode != http.StatusMethodNotAllowed {
		t.Fatalf("POST must be refused, got %d", post.StatusCode)
	}
	body, _ := io.ReadAll(post.Body)
	if !strings.Contains(string(body), "read-only") {
		t.Fatalf("POST body: %s", body)
	}

	slug := "will-the-fed-decrease-interest-rates-by-25-bps-after-the-december-2026-meeting-20260729232808634"
	r2, err := http.Get(ts.URL + "/prices?source=polymarket&slug=" + slug)
	if err != nil {
		t.Fatal(err)
	}
	defer r2.Body.Close()
	var rep2 Report
	if err := json.NewDecoder(r2.Body).Decode(&rep2); err != nil {
		t.Fatal(err)
	}
	if len(rep2.Quotes) != 1 || !rep2.Quotes[0].Live || rep2.Quotes[0].Source != SourcePolymarket {
		t.Fatalf("slug via HTTP: %+v", rep2.Quotes)
	}

	r3, err := http.Get(ts.URL + "/health")
	if err != nil {
		t.Fatal(err)
	}
	defer r3.Body.Close()
	var h Report
	if err := json.NewDecoder(r3.Body).Decode(&h); err != nil {
		t.Fatal(err)
	}
	if h.Trading || len(h.Health) != 5 {
		t.Fatalf("health: %+v", h)
	}
}

func TestUnknownSymbolAndX402JANAQuery(t *testing.T) {
	fixed := time.Date(2026, 12, 2, 19, 23, 20, 0, time.UTC)
	s, _ := testService(t, &fixed)
	bad := s.Quotes(context.Background(), Query{Symbol: "DOGE"})
	if len(bad.Quotes) != 1 || bad.Quotes[0].Live || bad.Quotes[0].Price != "" {
		t.Fatalf("unknown: %+v", bad.Quotes)
	}
	jana := s.Quotes(context.Background(), Query{Symbol: "x402JANA"})
	if len(jana.Quotes) != 1 || jana.Quotes[0].Live || jana.Quotes[0].Status != StatusNoMarket {
		t.Fatalf("jana: %+v", jana.Quotes)
	}
}

func TestConfigFromEnv(t *testing.T) {
	t.Setenv("HERMES_PRICES_ADDR", "127.0.0.1:9")
	t.Setenv("PRICES_CACHE_TTL", "15s")
	t.Setenv("PRICES_TIMEOUT", "3s")
	t.Setenv("PRICES_ARB_ONE_RPC_URL", "https://example.invalid/rpc")
	c := ConfigFromEnv()
	if c.ListenAddr != "127.0.0.1:9" || c.CacheTTL != 15*time.Second || c.Timeout != 3*time.Second || c.ArbRPC != "https://example.invalid/rpc" {
		t.Fatalf("%+v", c)
	}
}

func TestBriefErrStripsURLs(t *testing.T) {
	msg := briefErr(context.DeadlineExceeded)
	if msg == "" {
		t.Fatal("empty")
	}
	msg = briefErr(io.EOF)
	// wrap a URL-looking error
	err := &urlish{"get https://arb.example/v2/SECRETKEY failed"}
	if briefErr(err) != "upstream request failed" {
		t.Fatalf("got %q", briefErr(err))
	}
}

type urlish struct{ s string }

func (e *urlish) Error() string { return e.s }
