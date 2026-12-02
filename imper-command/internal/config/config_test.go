package config

import (
	"os"
	"path/filepath"
	"testing"
)

func TestDefaultsAndBundledConfig(t *testing.T) {
	if Default().Directives.Latency.HandshakeTimeoutMs != 500 {
		t.Fatal("default latency timeout must be 500ms")
	}
	c, err := Load(filepath.Join("..", "..", "config", "hermes.json"))
	if err != nil {
		t.Fatal(err)
	}
	if c.HandshakeTimeout().Milliseconds() != 500 || len(c.Sellers) < 2 {
		t.Fatalf("bundled config: %+v", c)
	}
}

func TestValidate(t *testing.T) {
	c := Default()
	c.Directives.PriceCeiling.Enabled = false
	if c.Validate() == nil {
		t.Fatal("price ceiling cannot be disabled")
	}
	c = Default()
	c.Directives.QualityFloor.Mode = "trust_me"
	if c.Validate() == nil {
		t.Fatal("bad mode must fail")
	}
	c = Default()
	c.Directives.QualityFloor.FirstPartBps = 10000
	if c.Validate() == nil {
		t.Fatal("first part 100% defeats the quality floor")
	}
}

func TestEnvOverrideTimeout(t *testing.T) {
	os.Setenv("HERMES_HANDSHAKE_TIMEOUT_MS", "750")
	defer os.Unsetenv("HERMES_HANDSHAKE_TIMEOUT_MS")
	c, err := Load("")
	if err != nil || c.Directives.Latency.HandshakeTimeoutMs != 750 {
		t.Fatalf("%v %+v", err, c.Directives.Latency)
	}
}

const (
	circleSepolia = "0x75faf114eafb1BDbe2F0316DF893fd58CE46AA4d"
	x402janaAddr  = "0x4D9b4ea6B9B2E629617dd3309FA90aaC6368c6Bc"
	wethSepolia   = "0x980B62Da83eFf3D4576C647993b0c1D7faf17c73"
	wethOne       = "0x82aF49447D8a07e3bd95BD0d56f35241523fBab1"
	wethLookalike = "0x1bdc540dEB9Ed1fA29964DeEcCc524A8f5e2198e"
)

func tok(chain uint64, addr, sym string, dec uint8) AllowedToken {
	return AllowedToken{ChainID: chain, Address: addr, Symbol: sym, Decimals: dec}
}

func TestDefaultAllowlistIsCircleUSDCX402JANAAndWETH(t *testing.T) {
	c := Default()
	if err := c.Validate(); err != nil {
		t.Fatal(err)
	}
	if !c.TokenAllowed(421614, circleSepolia) || !c.TokenAllowed(421614, "0x75FAF114EAFB1BDBE2F0316DF893FD58CE46AA4D") {
		t.Fatal("USDC must be allowed (case-insensitive address)")
	}
	if !c.TokenAllowed(421614, x402janaAddr) {
		t.Fatal("x402JANA must be allowed by default on Sepolia")
	}
	if !c.TokenAllowed(421614, wethSepolia) {
		t.Fatal("official Sepolia WETH must be allowed by default")
	}
	if !c.TokenAllowed(42161, wethOne) {
		t.Fatal("inert mainnet WETH stays on the list")
	}
	if c.TokenAllowed(421614, wethLookalike) {
		t.Fatal("unofficial WETH look-alike must not be allowlisted")
	}
	if c.TokenAllowed(42161, x402janaAddr) {
		t.Fatal("no mainnet x402JANA entry")
	}
	if c.TokenAllowed(1, circleSepolia) {
		t.Fatal("token is bound to its chain id")
	}
}

func TestAllowlistFromJSONReplacesDefault(t *testing.T) {
	dir := t.TempDir()
	p := filepath.Join(dir, "h.json")
	body := `{"allowed_tokens":[` +
		`{"chain_id":421614,"address":"` + circleSepolia + `","symbol":"USDC","decimals":6},` +
		`{"chain_id":421614,"address":"` + x402janaAddr + `","symbol":"x402JANA","decimals":6}]}`
	if err := os.WriteFile(p, []byte(body), 0o600); err != nil {
		t.Fatal(err)
	}
	c, err := Load(p)
	if err != nil {
		t.Fatal(err)
	}
	if !c.TokenAllowed(421614, x402janaAddr) || !c.TokenAllowed(421614, circleSepolia) {
		t.Fatalf("both must be allowed: %+v", c.AllowedTokens)
	}
	// only x402JANA listed: USDC is gone (replace semantics)
	if err := os.WriteFile(p, []byte(`{"allowed_tokens":[{"chain_id":421614,"address":"`+x402janaAddr+`","symbol":"x402JANA","decimals":6}]}`), 0o600); err != nil {
		t.Fatal(err)
	}
	c, err = Load(p)
	if err != nil {
		t.Fatal(err)
	}
	if c.TokenAllowed(421614, circleSepolia) {
		t.Fatal("setting allowed_tokens must replace the default")
	}
}

func TestAllowlistValidationRefusesBadEntries(t *testing.T) {
	usdc := tok(421614, circleSepolia, "USDC", 6)
	cases := map[string][]AllowedToken{
		"empty":                    {},
		"bad address":              {usdc, tok(421614, "0x1234", "BAD", 6)},
		"zero address":             {usdc, tok(421614, "0x0000000000000000000000000000000000000000", "ZERO", 6)},
		"decimals over 18":         {usdc, tok(421614, x402janaAddr, "x402JANA", 19)},
		"look-alike called WETH":   {usdc, tok(421614, wethLookalike, "WETH", 18)},
		"official WETH other name": {usdc, tok(421614, wethSepolia, "WRAPPED", 18)},
		"unsupported chain":        {usdc, tok(1, x402janaAddr, "x402JANA", 6)},
		"look-alike called USDC":   {usdc, tok(421614, x402janaAddr, "USDC", 6)},
		"lowercase usdc lookalike": {usdc, tok(421614, x402janaAddr, "usdc", 6)},
		"Circle under other name":  {tok(421614, circleSepolia, "CASH", 6)},
		"duplicate address":        {usdc, tok(421614, x402janaAddr, "A", 6), tok(421614, x402janaAddr, "B", 6)},
		"duplicate symbol":         {usdc, tok(421614, x402janaAddr, "A", 6), tok(421614, "0x5555555555555555555555555555555555555555", "a", 6)},
		"bad symbol":               {usdc, tok(421614, x402janaAddr, "x402 JANA", 6)},
	}
	for name, list := range cases {
		c := Default()
		c.AllowedTokens = list
		if c.Validate() == nil {
			t.Errorf("%s must be refused", name)
		}
	}
	c := Default()
	c.AllowedTokens = []AllowedToken{usdc, tok(421614, x402janaAddr, "x402JANA", 6), tok(421614, wethSepolia, "WETH", 18)}
	if err := c.Validate(); err != nil {
		t.Fatalf("USDC + x402JANA + WETH must be valid: %v", err)
	}
}
