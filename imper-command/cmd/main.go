// IMPER (also called HERMES) — the x402 protocol server / command layer.
// Receives W4RomanDecrees from JANA, negotiates with seller agents over x402, and sends
// SettlementProposals to JANUS. JANUS re-verifies everything, including on chain.
package main

import (
	"flag"
	"log"
	"net"
	"os"

	"google.golang.org/grpc"

	"github.com/kyronaextra/sovereign-nexus/imper-command/internal/config"
	"github.com/kyronaextra/sovereign-nexus/imper-command/internal/engine"
	"github.com/kyronaextra/sovereign-nexus/imper-command/internal/prices"
	"github.com/kyronaextra/sovereign-nexus/imper-command/internal/tlsconf"
	pb "github.com/kyronaextra/sovereign-nexus/shared-proto/generated/go/nexusv1"
)

func main() {
	path := flag.String("config", "config/hermes.json", "config file")
	flag.Parse()
	cfg, err := config.Load(*path)
	if err != nil {
		log.Fatalf("config: %v", err)
	}
	// Round 3: TLS / mTLS to JANUS from config paths. Plaintext only to a loopback JANUS, or on a
	// private network with HERMES_ALLOW_INSECURE=true (docker-compose).
	creds, err := tlsconf.Dial(cfg, os.Getenv("HERMES_ALLOW_INSECURE") == "true")
	if err != nil {
		log.Fatalf("janus transport: %v", err)
	}
	conn, err := grpc.NewClient(cfg.JanusAddr, creds)
	if err != nil {
		log.Fatalf("janus: %v", err)
	}
	defer conn.Close()
	eng := engine.New(cfg, engine.GRPCVault{C: pb.NewJanusClient(conn)})

	// Read-only live price feed (Coinbase, Polymarket, Arbitrum slot0). No trading.
	// Default listen is loopback :57053; set HERMES_PRICES_ADDR=off to disable.
	go func() {
		if err := prices.New(prices.ConfigFromEnv()).Serve(); err != nil {
			log.Printf("prices feed: %v", err)
		}
	}()

	if err := tlsconf.CheckListen(cfg, os.Getenv("HERMES_ALLOW_INSECURE") == "true"); err != nil {
		log.Fatalf("listener: %v", err)
	}
	lis, err := net.Listen("tcp", cfg.ListenAddr)
	if err != nil {
		log.Fatal(err)
	}
	opts, err := tlsconf.Server(cfg)
	if err != nil {
		log.Fatalf("listener tls: %v", err)
	}
	s := grpc.NewServer(opts...)
	pb.RegisterImperServer(s, eng)
	log.Printf("IMPER/HERMES listening on %s (tls=%t, mtls=%t, janus=%s, janus tls=%t, reported state=%t, handshake timeout=%s, quality floor=%s, zk routing=%s)",
		cfg.ListenAddr, cfg.TLS.ServerCertPath != "", cfg.TLS.ClientCAPath != "", cfg.JanusAddr, cfg.TLS.CACertPath != "",
		cfg.RPCURLEnv != "", cfg.HandshakeTimeout(), cfg.Directives.QualityFloor.Mode, eng.ZK.Name())
	log.Fatal(s.Serve(lis))
}
