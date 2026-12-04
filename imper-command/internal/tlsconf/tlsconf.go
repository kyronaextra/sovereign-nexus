// Package tlsconf builds gRPC transport credentials for the tiers from PEM file paths (round 3).
// Every failure is an error (never a silent fall-back to plaintext).
package tlsconf

import (
	"crypto/tls"
	"crypto/x509"
	"fmt"
	"net"
	"os"

	"google.golang.org/grpc"
	"google.golang.org/grpc/credentials"
	"google.golang.org/grpc/credentials/insecure"

	"github.com/kyronaextra/sovereign-nexus/imper-command/internal/config"
)

func pool(path string) (*x509.CertPool, error) {
	pem, err := os.ReadFile(path)
	if err != nil {
		return nil, fmt.Errorf("read CA: %w", err)
	}
	p := x509.NewCertPool()
	if !p.AppendCertsFromPEM(pem) {
		return nil, fmt.Errorf("CA file %s holds no PEM certificate", path)
	}
	return p, nil
}

// Dial returns the credentials IMPER uses to reach JANUS: TLS (optionally with a client cert) when
// tls.ca_cert_path is set, otherwise plaintext, which is allowed only to a loopback JANUS address
// unless allowPlaintextRemote (e.g. the private compose network) is true.
func Dial(c config.Config, allowPlaintextRemote bool) (grpc.DialOption, error) {
	t := c.TLS
	if t.CACertPath == "" {
		if !allowPlaintextRemote && !IsLoopback(c.JanusAddr) {
			return nil, fmt.Errorf("plaintext to non-loopback janus_addr %q: set tls.ca_cert_path (or HERMES_ALLOW_INSECURE=true on a private network)", c.JanusAddr)
		}
		return grpc.WithTransportCredentials(insecure.NewCredentials()), nil
	}
	roots, err := pool(t.CACertPath)
	if err != nil {
		return nil, err
	}
	tc := &tls.Config{RootCAs: roots, MinVersion: tls.VersionTLS12}
	if t.ClientCertPath != "" {
		cert, err := tls.LoadX509KeyPair(t.ClientCertPath, t.ClientKeyPath)
		if err != nil {
			return nil, fmt.Errorf("client cert: %w", err)
		}
		tc.Certificates = []tls.Certificate{cert}
	}
	return grpc.WithTransportCredentials(credentials.NewTLS(tc)), nil
}

// Server returns the IMPER listener options: none (plaintext) without a server cert, TLS with one,
// and REQUIRED client certificates when tls.client_ca_path is also set.
func Server(c config.Config) ([]grpc.ServerOption, error) {
	t := c.TLS
	if t.ServerCertPath == "" {
		return nil, nil
	}
	cert, err := tls.LoadX509KeyPair(t.ServerCertPath, t.ServerKeyPath)
	if err != nil {
		return nil, fmt.Errorf("server cert: %w", err)
	}
	tc := &tls.Config{Certificates: []tls.Certificate{cert}, MinVersion: tls.VersionTLS12}
	if t.ClientCAPath != "" {
		cas, err := pool(t.ClientCAPath)
		if err != nil {
			return nil, err
		}
		tc.ClientCAs = cas
		tc.ClientAuth = tls.RequireAndVerifyClientCert
	}
	return []grpc.ServerOption{grpc.Creds(credentials.NewTLS(tc))}, nil
}

// CheckListen refuses to start IMPER's gRPC listener in plaintext on a non-loopback address: that would let
// anyone who can reach the port submit decrees with no authentication. It mirrors JANUS's rule
// (allow_insecure_listen). A server certificate (TLS, ideally with tls.client_ca_path for mutual TLS) satisfies it;
// otherwise the operator must opt in explicitly (HERMES_ALLOW_INSECURE=true, e.g. a private compose network).
func CheckListen(c config.Config, allowInsecure bool) error {
	if c.TLS.ServerCertPath != "" || IsLoopback(c.ListenAddr) || allowInsecure {
		return nil
	}
	return fmt.Errorf("plaintext listener on non-loopback listen_addr %q: set tls.server_cert_path/server_key_path (and tls.client_ca_path for mTLS), bind to 127.0.0.1, or set HERMES_ALLOW_INSECURE=true on a private network", c.ListenAddr)
}

// IsLoopback reports whether host:port names 127.0.0.0/8, ::1 or localhost.
func IsLoopback(addr string) bool {
	host, _, err := net.SplitHostPort(addr)
	if err != nil {
		host = addr
	}
	if host == "localhost" {
		return true
	}
	ip := net.ParseIP(host)
	return ip != nil && ip.IsLoopback()
}
