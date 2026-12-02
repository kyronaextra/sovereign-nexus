// IMPER (also called HERMES) — the x402 protocol server / command layer.
// Receives W4RomanDecrees from JANA, negotiates with seller agents over x402, and sends
// SettlementProposals to JANUS. JANUS re-verifies everything, including on chain.
package main

import (
	"crypto/tls"
	"crypto/x509"
	"flag"
	"log"
	"net"
	"os"

	"google.golang.org/grpc"
	"google.golang.org/grpc/credentials"
	"google.golang.org/grpc/credentials/insecure"

	"github.com/kyronaextra/sovereign-nexus/imper-command/internal/config"
	"github.com/kyronaextra/sovereign-nexus/imper-command/internal/engine"
	pb "github.com/kyronaextra/sovereign-nexus/shared-proto/generated/go/nexusv1"
)

// dialCredentials returns TLS creds when a CA is configured, else plaintext (loopback/tests only).
func dialCredentials(cfg config.Config) (grpc.DialOption, error) {
	if cfg.TLS.CACertPath == "" {
		return grpc.WithTransportCredentials(insecure.NewCredentials()), nil
	}
	caPEM, err := os.ReadFile(cfg.TLS.CACertPath)
	if err != nil {
		return nil, err
	}
	pool := x509.NewCertPool()
	if !pool.AppendCertsFromPEM(caPEM) {
		return nil, err
	}
	tc := &tls.Config{RootCAs: pool}
	if cfg.TLS.ClientCertPath != "" && cfg.TLS.ClientKeyPath != "" {
		cert, err := tls.LoadX509KeyPair(cfg.TLS.ClientCertPath, cfg.TLS.ClientKeyPath)
		if err != nil {
			return nil, err
		}
		tc.Certificates = []tls.Certificate{cert}
	}
	return grpc.WithTransportCredentials(credentials.NewTLS(tc)), nil
}

func main() {
	path := flag.String("config", "config/hermes.json", "config file")
	flag.Parse()
	cfg, err := config.Load(*path)
	if err != nil {
		log.Fatalf("config: %v", err)
	}
	creds, err := dialCredentials(cfg)
	if err != nil {
		log.Fatalf("tls: %v", err)
	}
	conn, err := grpc.NewClient(cfg.JanusAddr, creds)
	if err != nil {
		log.Fatalf("janus: %v", err)
	}
	defer conn.Close()
	eng := engine.New(cfg, engine.GRPCVault{C: pb.NewJanusClient(conn)})

	lis, err := net.Listen("tcp", cfg.ListenAddr)
	if err != nil {
		log.Fatal(err)
	}
	var opts []grpc.ServerOption
	if cfg.TLS.CACertPath != "" {
		caPEM, err := os.ReadFile(cfg.TLS.CACertPath)
		if err != nil {
			log.Fatal(err)
		}
		pool := x509.NewCertPool()
		pool.AppendCertsFromPEM(caPEM)
		serverCert, err := tls.LoadX509KeyPair(cfg.TLS.ServerCertPath, cfg.TLS.ServerKeyPath)
		if err != nil {
			log.Fatal(err)
		}
		opts = append(opts, grpc.Creds(credentials.NewTLS(&tls.Config{
			Certificates: []tls.Certificate{serverCert},
			ClientCAs:    pool,
			ClientAuth:   tls.RequireAndVerifyClientCert,
		})))
	}
	s := grpc.NewServer(opts...)
	pb.RegisterImperServer(s, eng)
	log.Printf("IMPER/HERMES listening on %s (janus=%s, handshake timeout=%s, quality floor=%s, zk routing=%s)",
		cfg.ListenAddr, cfg.JanusAddr, cfg.HandshakeTimeout(), cfg.Directives.QualityFloor.Mode, eng.ZK.Name())
	log.Fatal(s.Serve(lis))
}
