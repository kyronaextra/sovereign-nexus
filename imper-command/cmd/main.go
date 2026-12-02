// IMPER (also called HERMES) — the x402 protocol server / command layer.
// Receives W4RomanDecrees from JANA, negotiates with seller agents over x402, and sends
// SettlementProposals to JANUS. JANUS re-verifies everything, including on chain.
package main

import (
	"flag"
	"log"
	"net"

	"google.golang.org/grpc"
	"google.golang.org/grpc/credentials/insecure"

	"github.com/kyronaextra/sovereign-nexus/imper-command/internal/config"
	"github.com/kyronaextra/sovereign-nexus/imper-command/internal/engine"
	pb "github.com/kyronaextra/sovereign-nexus/shared-proto/generated/go/nexusv1"
)

func main() {
	path := flag.String("config", "config/hermes.json", "config file")
	flag.Parse()
	cfg, err := config.Load(*path)
	if err != nil {
		log.Fatalf("config: %v", err)
	}
	// Local/dev transport. Use TLS/mTLS between tiers before anything beyond testnet.
	conn, err := grpc.NewClient(cfg.JanusAddr, grpc.WithTransportCredentials(insecure.NewCredentials()))
	if err != nil {
		log.Fatalf("janus: %v", err)
	}
	defer conn.Close()
	eng := engine.New(cfg, engine.GRPCVault{C: pb.NewJanusClient(conn)})

	lis, err := net.Listen("tcp", cfg.ListenAddr)
	if err != nil {
		log.Fatal(err)
	}
	s := grpc.NewServer()
	pb.RegisterImperServer(s, eng)
	log.Printf("IMPER/HERMES listening on %s (janus=%s, handshake timeout=%s, quality floor=%s, zk routing=%s)",
		cfg.ListenAddr, cfg.JanusAddr, cfg.HandshakeTimeout(), cfg.Directives.QualityFloor.Mode, eng.ZK.Name())
	log.Fatal(s.Serve(lis))
}
