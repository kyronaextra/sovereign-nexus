// Package config loads HERMES configuration (JSON file + env overrides). No secrets live here.
package config

import (
	"encoding/json"
	"fmt"
	"os"
	"strconv"
	"time"
)

type Seller struct {
	ID  string `json:"id"`
	URL string `json:"url"`
}

type PriceCeiling struct {
	Enabled bool `json:"enabled"`
}

// QualityFloor modes:
//
//	"two_part"   – pay first_part_bps of the price, receive data, verify sha256 commitment, then pay the rest.
//	"hash_proof" – seller must commit to a sha256 before payment; data that does not match is discarded.
type QualityFloor struct {
	Mode         string `json:"mode"`
	FirstPartBps uint64 `json:"first_part_bps"`
}

type Privacy struct {
	RefuseFields []string `json:"refuse_fields"`
	Line         string   `json:"line"`
}

type Latency struct {
	HandshakeTimeoutMs int `json:"handshake_timeout_ms"`
}

type Directives struct {
	PriceCeiling PriceCeiling `json:"price_ceiling"`
	QualityFloor QualityFloor `json:"quality_floor"`
	Privacy      Privacy      `json:"privacy"`
	Latency      Latency      `json:"latency"`
}

type Mush struct {
	MaxBytes    int  `json:"max_bytes"`
	RequireJSON bool `json:"require_json"`
	DropEmpty   bool `json:"drop_empty"`
}

// TLS holds PEM file PATHS (never inline material) for TLS between tiers (round 3). All optional.
//
// Client side (IMPER -> JANUS): ca_cert_path turns TLS on and is the CA JANUS's cert must chain to;
// client_cert_path + client_key_path (both or neither) are presented for mutual TLS.
// Server side (JANA -> IMPER): server_cert_path + server_key_path (both or neither) turn TLS on for
// the IMPER listener; with client_ca_path set as well, every caller MUST present a cert from it.
type TLS struct {
	CACertPath     string `json:"ca_cert_path"`
	ClientCertPath string `json:"client_cert_path"`
	ClientKeyPath  string `json:"client_key_path"`
	ServerCertPath string `json:"server_cert_path"`
	ServerKeyPath  string `json:"server_key_path"`
	ClientCAPath   string `json:"client_ca_path"`
}

type Config struct {
	ListenAddr      string     `json:"listen_addr"`
	JanusAddr       string     `json:"janus_addr"`
	ProposalTTLSecs int64      `json:"proposal_ttl_secs"`
	Sellers         []Seller   `json:"sellers"`
	Directives      Directives `json:"directives"`
	Mush            Mush       `json:"mush"`
	// RPCURLEnv optionally NAMES an env var holding a read-only RPC URL (round 3). When set, IMPER
	// fills ReportedChainState for every part so JANUS's Lying-Gateway comparison runs on real
	// traffic. The value is read at call time and never logged; IMPER still never signs or sends.
	RPCURLEnv string `json:"rpc_url_env"`
	TLS       TLS    `json:"tls"`
	// AllowedTokens is the pre-filter allowlist (default: Circle USDC + x402JANA on Sepolia). Setting it replaces the
	// default. JANUS keeps its own, authoritative list. See tokens.go.
	AllowedTokens []AllowedToken `json:"allowed_tokens"`
}

const DefaultPrivacyLine = "I do not provide identity; I provide payment proofs. Proceed with the x402 protocol or disconnect."

func Default() Config {
	return Config{
		ListenAddr:      "127.0.0.1:57051",
		JanusAddr:       "127.0.0.1:57052",
		ProposalTTLSecs: 120,
		Directives: Directives{
			PriceCeiling: PriceCeiling{Enabled: true},
			QualityFloor: QualityFloor{Mode: "two_part", FirstPartBps: 1000},
			Privacy: Privacy{
				RefuseFields: []string{"identity", "name", "email", "phone", "api_key", "apikey", "private_key", "seed", "wallet", "wallet_address", "kyc"},
				Line:         DefaultPrivacyLine,
			},
			Latency: Latency{HandshakeTimeoutMs: 500},
		},
		Mush:          Mush{MaxBytes: 1 << 20, DropEmpty: true},
		AllowedTokens: DefaultAllowedTokens(),
	}
}

func (c Config) HandshakeTimeout() time.Duration {
	return time.Duration(c.Directives.Latency.HandshakeTimeoutMs) * time.Millisecond
}

func (c Config) Validate() error {
	if !c.Directives.PriceCeiling.Enabled {
		return fmt.Errorf("price_ceiling must stay enabled (Directive 1 is a hard cap)")
	}
	switch c.Directives.QualityFloor.Mode {
	case "two_part":
		if b := c.Directives.QualityFloor.FirstPartBps; b == 0 || b >= 10000 {
			return fmt.Errorf("first_part_bps must be between 1 and 9999")
		}
	case "hash_proof":
	default:
		return fmt.Errorf("quality_floor.mode must be two_part or hash_proof")
	}
	if c.Directives.Latency.HandshakeTimeoutMs <= 0 {
		return fmt.Errorf("handshake_timeout_ms must be > 0")
	}
	if c.ProposalTTLSecs <= 0 {
		return fmt.Errorf("proposal_ttl_secs must be > 0")
	}
	if err := c.validateTokens(); err != nil {
		return err
	}
	t := c.TLS
	if (t.ClientCertPath == "") != (t.ClientKeyPath == "") {
		return fmt.Errorf("tls.client_cert_path and tls.client_key_path must be set together")
	}
	if t.ClientCertPath != "" && t.CACertPath == "" {
		return fmt.Errorf("tls.client_cert_path needs tls.ca_cert_path (a client cert over plaintext is meaningless)")
	}
	if (t.ServerCertPath == "") != (t.ServerKeyPath == "") {
		return fmt.Errorf("tls.server_cert_path and tls.server_key_path must be set together")
	}
	if t.ClientCAPath != "" && t.ServerCertPath == "" {
		return fmt.Errorf("tls.client_ca_path needs tls.server_cert_path/server_key_path")
	}
	return nil
}

// Load reads a JSON file (if path is non-empty) over the defaults, then applies env overrides.
func Load(path string) (Config, error) {
	c := Default()
	if path != "" {
		b, err := os.ReadFile(path)
		if err != nil {
			return c, err
		}
		if err := json.Unmarshal(b, &c); err != nil {
			return c, err
		}
	}
	if v := os.Getenv("HERMES_LISTEN_ADDR"); v != "" {
		c.ListenAddr = v
	}
	if v := os.Getenv("JANUS_ADDR"); v != "" {
		c.JanusAddr = v
	}
	if v := os.Getenv("HERMES_HANDSHAKE_TIMEOUT_MS"); v != "" {
		n, err := strconv.Atoi(v)
		if err != nil {
			return c, fmt.Errorf("HERMES_HANDSHAKE_TIMEOUT_MS: %w", err)
		}
		c.Directives.Latency.HandshakeTimeoutMs = n
	}
	if c.Directives.Privacy.Line == "" {
		c.Directives.Privacy.Line = DefaultPrivacyLine
	}
	return c, c.Validate()
}
