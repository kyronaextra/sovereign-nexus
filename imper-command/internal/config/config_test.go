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
