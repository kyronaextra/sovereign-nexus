// x402d — spec-native x402 facilitator + seller HTTP service (Phase 1).
//
// Env:
//   X402_LISTEN        HTTP bind (default 127.0.0.1:57054)
//   X402_NETWORK       payment network label ("arbitrum")
//   X402_CHAIN_ID      numeric chain id (default 42161)
//   X402_ASSET         token contract accepting payments (USDC on Arbitrum One)
//   X402_TOKEN_NAME    EIP-712 domain name   (default "USD Coin")
//   X402_VERSION       EIP-712 domain version (default "2")
//   X402_PRICE         seller price in token base units (default 10000)
//   X402_PAY_TO        seller receive address (required unless facilitator-only)
//   X402_DRY_RUN       "1" = settlement logged, never broadcast (default 1)
//   X402_FACILITATOR_ONLY "1" = expose /verify,/settle without the resource
package main

import (
	"log"
	"net/http"
	"os"
	"strconv"
	"strings"

	"github.com/kyronaextra/sovereign-nexus/imper-command/internal/x402real"
)

func env(k, d string) string {
	if v := os.Getenv(k); v != "" {
		return v
	}
	return d
}

func main() {
	listen := env("X402_LISTEN", "127.0.0.1:57054")
	dry := env("X402_DRY_RUN", "1") != "0"
	cfg := x402real.Config{
		Network:   env("X402_NETWORK", "arbitrum"),
		ChainID:   mustChain(env("X402_CHAIN_ID", "42161")),
		Asset:     strings.ToLower(env("X402_ASSET", "0xaf88d065e77c8cC2239327C5EDb3A432268e5831")),
		TokenName: env("X402_TOKEN_NAME", "USD Coin"),
		Version:   env("X402_VERSION", "2"),
		DryRun:    dry,
	}

	if env("X402_FACILITATOR_ONLY", "0") == "1" {
		log.Printf("x402d facilitator-only on %s (network=%s chain=%d asset=%s dryRun=%v)",
			listen, cfg.Network, cfg.ChainID, cfg.Asset, cfg.DryRun)
		log.Fatal(http.ListenAndServe(listen, cfg.Mux()))
		return
	}

	seller := &x402real.Seller{
		Price:          mustUint(env("X402_PRICE", "10000")),
		PayTo:          env("X402_PAY_TO", "0x1111111111111111111111111111111111111111"),
		Description:    env("X402_DESCRIPTION", "Sovereign Nexus data asset (real x402)"),
		Data:           []byte(`{"asset":"traffic_data","note":"real x402 flow, dry-run settlement"}`),
		
		FacilitatorCfg: cfg,
	}
	seller.Requirements = []string{"none — privacy directive enforced"}
	mux := http.NewServeMux()
	mux.Handle("/asset/traffic-data", seller)
	mux.Handle("/", cfg.Mux()) // /verify /settle /health
	log.Printf("x402d on %s (network=%s chain=%d asset=%s payTo=%s price=%s dryRun=%v)",
		listen, cfg.Network, cfg.ChainID, cfg.Asset, seller.PayTo, uintStr(seller.Price), cfg.DryRun)
	log.Fatal(http.ListenAndServe(listen, mux))
}

func mustChain(s string) uint64 {
	v, err := strconv.ParseUint(s, 10, 64)
	if err != nil {
		log.Fatalf("X402_CHAIN_ID: %v", err)
	}
	return v
}

func mustUint(s string) uint64 {
	v, err := strconv.ParseUint(s, 10, 64)
	if err != nil {
		log.Fatalf("X402_PRICE: %v", err)
	}
	return v
}

func uintStr(u uint64) string {
	return strconv.FormatUint(u, 10)
}
