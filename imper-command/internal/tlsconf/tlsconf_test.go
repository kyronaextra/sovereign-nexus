package tlsconf

import (
	"context"
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/x509"
	"crypto/x509/pkix"
	"encoding/pem"
	"math/big"
	"net"
	"os"
	"path/filepath"
	"testing"
	"time"

	"google.golang.org/grpc"
	"google.golang.org/grpc/health"
	healthpb "google.golang.org/grpc/health/grpc_health_v1"

	"github.com/kyronaextra/sovereign-nexus/imper-command/internal/config"
)

// Certificates are generated at test time; nothing is committed.
type node struct {
	cert *x509.Certificate
	key  *ecdsa.PrivateKey
	pem  []byte
	kpem []byte
}

func mk(t *testing.T, cn string, parent *node, isCA bool) *node {
	t.Helper()
	key, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	tpl := &x509.Certificate{
		SerialNumber: big.NewInt(time.Now().UnixNano()), Subject: pkix.Name{CommonName: cn},
		NotBefore: time.Now().Add(-time.Minute), NotAfter: time.Now().Add(time.Hour),
		KeyUsage:    x509.KeyUsageDigitalSignature | x509.KeyUsageCertSign,
		ExtKeyUsage: []x509.ExtKeyUsage{x509.ExtKeyUsageServerAuth, x509.ExtKeyUsageClientAuth},
		DNSNames:    []string{"localhost"}, IsCA: isCA, BasicConstraintsValid: true,
	}
	signer, signKey := tpl, key
	if parent != nil {
		signer, signKey = parent.cert, parent.key
	}
	der, err := x509.CreateCertificate(rand.Reader, tpl, signer, &key.PublicKey, signKey)
	if err != nil {
		t.Fatal(err)
	}
	c, _ := x509.ParseCertificate(der)
	kd, _ := x509.MarshalECPrivateKey(key)
	return &node{c, key, pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: der}), pem.EncodeToMemory(&pem.Block{Type: "EC PRIVATE KEY", Bytes: kd})}
}

func write(t *testing.T, name string, b []byte) string {
	p := filepath.Join(t.TempDir(), name)
	if err := os.WriteFile(p, b, 0o600); err != nil {
		t.Fatal(err)
	}
	return p
}

func serve(t *testing.T, c config.Config) string {
	opts, err := Server(c)
	if err != nil {
		t.Fatal(err)
	}
	s := grpc.NewServer(opts...)
	healthpb.RegisterHealthServer(s, health.NewServer())
	l, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	go func() { _ = s.Serve(l) }()
	t.Cleanup(s.Stop)
	_, port, _ := net.SplitHostPort(l.Addr().String())
	return "localhost:" + port
}

func call(t *testing.T, c config.Config, addr string) error {
	c.JanusAddr = addr
	opt, err := Dial(c, false)
	if err != nil {
		return err
	}
	conn, err := grpc.NewClient(addr, opt)
	if err != nil {
		return err
	}
	defer conn.Close()
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	_, err = healthpb.NewHealthClient(conn).Check(ctx, &healthpb.HealthCheckRequest{})
	return err
}

func TestMutualTLSRoundTripAndRefusals(t *testing.T) {
	ca := mk(t, "tier ca", nil, true)
	srv := mk(t, "localhost", ca, false)
	cli := mk(t, "hermes", ca, false)
	other := mk(t, "other ca", nil, true)
	stranger := mk(t, "stranger", other, false)

	sc := config.Default()
	sc.TLS = config.TLS{ServerCertPath: write(t, "s.pem", srv.pem), ServerKeyPath: write(t, "s.key", srv.kpem), ClientCAPath: write(t, "ca.pem", ca.pem)}
	addr := serve(t, sc)

	good := config.Default()
	good.TLS = config.TLS{CACertPath: write(t, "ca.pem", ca.pem), ClientCertPath: write(t, "c.pem", cli.pem), ClientKeyPath: write(t, "c.key", cli.kpem)}
	if err := call(t, good, addr); err != nil {
		t.Fatalf("mTLS round trip failed: %v", err)
	}
	noCert := config.Default()
	noCert.TLS = config.TLS{CACertPath: good.TLS.CACertPath}
	if call(t, noCert, addr) == nil {
		t.Fatal("client without a cert must be refused")
	}
	wrongCA := config.Default()
	wrongCA.TLS = config.TLS{CACertPath: good.TLS.CACertPath, ClientCertPath: write(t, "x.pem", stranger.pem), ClientKeyPath: write(t, "x.key", stranger.kpem)}
	if call(t, wrongCA, addr) == nil {
		t.Fatal("client cert from another CA must be refused")
	}
	untrusting := config.Default()
	untrusting.TLS = config.TLS{CACertPath: write(t, "o.pem", other.pem), ClientCertPath: good.TLS.ClientCertPath, ClientKeyPath: good.TLS.ClientKeyPath}
	if call(t, untrusting, addr) == nil {
		t.Fatal("server cert from an untrusted CA must be refused by the client")
	}
}

func TestDialFailsClosed(t *testing.T) {
	c := config.Default()
	c.JanusAddr = "janus:57052"
	if _, err := Dial(c, false); err == nil {
		t.Fatal("plaintext to a non-loopback JANUS must be refused without the opt-in")
	}
	if _, err := Dial(c, true); err != nil {
		t.Fatalf("opt-in plaintext: %v", err)
	}
	c.JanusAddr = "127.0.0.1:57052"
	if _, err := Dial(c, false); err != nil {
		t.Fatalf("loopback plaintext: %v", err)
	}
	c.TLS.CACertPath = write(t, "junk.pem", []byte("not a pem"))
	if _, err := Dial(c, true); err == nil {
		t.Fatal("a CA file with no certificate must be an error (was nil-with-nil-error in Venice's draft)")
	}
	c.TLS.CACertPath = filepath.Join(t.TempDir(), "missing.pem")
	if _, err := Dial(c, true); err == nil {
		t.Fatal("missing CA must be an error")
	}
}

func TestServerTLSErrors(t *testing.T) {
	c := config.Default()
	if o, err := Server(c); err != nil || o != nil {
		t.Fatal("no server cert = plaintext, no error")
	}
	c.TLS.ServerCertPath, c.TLS.ServerKeyPath = "/nonexistent/s.pem", "/nonexistent/s.key"
	if _, err := Server(c); err == nil {
		t.Fatal("unreadable server cert must be an error")
	}
}

func TestConfigValidationPairs(t *testing.T) {
	for _, tl := range []config.TLS{
		{ClientCertPath: "c"},
		{ClientCertPath: "c", ClientKeyPath: "k"},
		{ServerCertPath: "s"},
		{ClientCAPath: "ca"},
	} {
		c := config.Default()
		c.TLS = tl
		if c.Validate() == nil {
			t.Fatalf("want error for %+v", tl)
		}
	}
	for _, a := range []string{"127.0.0.1:1", "[::1]:1", "localhost:1"} {
		if !IsLoopback(a) {
			t.Fatalf("%s is loopback", a)
		}
	}
	for _, a := range []string{"0.0.0.0:1", "janus:57052", "10.0.0.1:1"} {
		if IsLoopback(a) {
			t.Fatalf("%s is not loopback", a)
		}
	}
}

func TestCheckListenFailsClosed(t *testing.T) {
	c := config.Default()
	if err := CheckListen(c, false); err != nil {
		t.Fatalf("default config must listen on loopback and pass: %v (listen_addr=%s)", err, c.ListenAddr)
	}
	if !IsLoopback(c.ListenAddr) {
		t.Fatalf("default listen_addr %q must be loopback", c.ListenAddr)
	}
	for _, a := range []string{"0.0.0.0:57051", "10.0.0.5:57051", ":57051", "[::]:57051", "imper:57051"} {
		c.ListenAddr = a
		if CheckListen(c, false) == nil {
			t.Fatalf("plaintext on %s must be refused without TLS or the opt-in", a)
		}
		if err := CheckListen(c, true); err != nil {
			t.Fatalf("explicit opt-in on %s: %v", a, err)
		}
	}
	c.ListenAddr = "0.0.0.0:57051"
	c.TLS.ServerCertPath, c.TLS.ServerKeyPath = "s.pem", "s.key"
	if err := CheckListen(c, false); err != nil {
		t.Fatalf("a server certificate satisfies the guard: %v", err)
	}
}
