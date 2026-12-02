package negotiator

import (
	"context"
	"errors"
	"net/http/httptest"
	"testing"
	"time"

	imper "github.com/kyronaextra/sovereign-nexus/imper-command/internal"
	"github.com/kyronaextra/sovereign-nexus/imper-command/internal/config"
	"github.com/kyronaextra/sovereign-nexus/imper-command/internal/mockseller"
)

const usdc = "0x75faf114eafb1BDbe2F0316DF893fd58CE46AA4d"

func want() Want {
	return Want{IntentID: "i1", Asset: "traffic_data", MaxPrice: 100000, ChainID: 421614, Token: usdc}
}

func TestAllSellersFailGivesAttempts(t *testing.T) {
	bad := httptest.NewServer(&mockseller.Seller{Price: 1, PayTo: "0x1111111111111111111111111111111111111111", Token: "0x3333333333333333333333333333333333333333", Data: []byte("x")})
	defer bad.Close()
	c := config.Default()
	c.Sellers = []config.Seller{{ID: "wrong-token", URL: bad.URL}, {ID: "down", URL: "http://127.0.0.1:1"}}
	_, att, err := New(c, imper.NewClient()).Negotiate(context.Background(), want())
	if !errors.Is(err, ErrNoDeal) || len(att) != 2 || att[0].Outcome != OutcomeRefused || att[1].Outcome != OutcomeError {
		t.Fatalf("%v %+v", err, att)
	}
}

func TestUnstableSellerSkippedDuringCooldown(t *testing.T) {
	slow := httptest.NewServer(&mockseller.Seller{Price: 1, Token: usdc, Delay: time.Second, Data: []byte("x")})
	defer slow.Close()
	c := config.Default()
	c.Directives.Latency.HandshakeTimeoutMs = 50
	c.Sellers = []config.Seller{{ID: "slow", URL: slow.URL}}
	r := New(c, imper.NewClient())
	_, att, _ := r.Negotiate(context.Background(), want())
	if att[0].Outcome != OutcomeUnstable {
		t.Fatalf("%+v", att)
	}
	_, att, _ = r.Negotiate(context.Background(), want())
	if att[0].Outcome != OutcomeSkipped {
		t.Fatalf("second pass should skip: %+v", att)
	}
}
