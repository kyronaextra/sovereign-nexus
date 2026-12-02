package prices

import (
	"net/http"
	"os"
	"strings"
	"time"
)

const (
	DefaultListen  = "127.0.0.1:57053"
	DefaultTTL     = 12 * time.Second
	DefaultTimeout = 4 * time.Second

	DefaultCoinbaseExchange = "https://api.exchange.coinbase.com"
	DefaultCoinbaseSpot     = "https://api.coinbase.com"
	DefaultPolymarketGamma  = "https://gamma-api.polymarket.com"
	DefaultArbOneRPC        = "https://arb1.arbitrum.io/rpc"

	UserAgent = "SovereignNexus/prices-readonly/0.1"
)

// Known Coinbase Exchange tickers we fetch. USDC-USD is requested too, but
// Exchange has no such product (verified 2026-12-02); see coinbase.go.
// JITOSOL-USD and VVV-USD are public Exchange tickers for assets Kyleigh holds (read-only).
var CoinbasePairs = []string{"ETH-USD", "BTC-USD", "USDC-USD", "SOL-USD", "JITOSOL-USD", "VVV-USD"}

// Config is fully injectable so tests can use recorded fixtures and a fake clock.
type Config struct {
	ListenAddr     string
	CacheTTL       time.Duration
	Timeout        time.Duration
	CoinbaseBase   string
	CoinbaseSpot   string
	PolymarketBase string
	ArbRPC         string
	HTTP           *http.Client
	Now            func() time.Time
	// StrictListen makes Serve return a listen error instead of logging and continuing.
	StrictListen bool
}

// ConfigFromEnv loads listen/TTL/timeout/RPC overrides. No secrets are required.
func ConfigFromEnv() Config {
	c := Config{
		ListenAddr:     DefaultListen,
		CacheTTL:       DefaultTTL,
		Timeout:        DefaultTimeout,
		CoinbaseBase:   DefaultCoinbaseExchange,
		CoinbaseSpot:   DefaultCoinbaseSpot,
		PolymarketBase: DefaultPolymarketGamma,
		ArbRPC:         DefaultArbOneRPC,
	}
	if v := os.Getenv("HERMES_PRICES_ADDR"); v != "" {
		c.ListenAddr = v
	}
	if v := os.Getenv("PRICES_CACHE_TTL"); v != "" {
		if d, err := time.ParseDuration(v); err == nil && d >= time.Second && d <= time.Minute {
			c.CacheTTL = d
		}
	}
	if v := os.Getenv("PRICES_TIMEOUT"); v != "" {
		if d, err := time.ParseDuration(v); err == nil && d >= time.Second && d <= 30*time.Second {
			c.Timeout = d
		}
	}
	// Prefer a dedicated prices RPC so a key-bearing Sepolia URL is never reused by accident.
	if v := firstEnv("PRICES_ARB_ONE_RPC_URL", "ARB_ONE_RPC_URL"); v != "" {
		c.ArbRPC = v
	}
	return c
}

func firstEnv(keys ...string) string {
	for _, k := range keys {
		if v := strings.TrimSpace(os.Getenv(k)); v != "" {
			return v
		}
	}
	return ""
}
