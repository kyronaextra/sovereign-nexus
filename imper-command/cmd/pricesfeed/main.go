// pricesfeed is a standalone, read-only HTTP price server (no Janus, no signing).
// Used by scripts/price_feeds_smoke.sh and for local debugging. Not a trading bot.
package main

import (
	"flag"
	"log"

	"github.com/kyronaextra/sovereign-nexus/imper-command/internal/prices"
)

func main() {
	listen := flag.String("listen", prices.DefaultListen, "listen address (loopback recommended)")
	flag.Parse()
	cfg := prices.ConfigFromEnv()
	cfg.ListenAddr = *listen
	cfg.StrictListen = true
	s := prices.New(cfg)
	log.Printf("pricesfeed: read-only quotes on http://%s (no trading, no auth, no keys)", *listen)
	log.Fatal(s.Serve())
}
