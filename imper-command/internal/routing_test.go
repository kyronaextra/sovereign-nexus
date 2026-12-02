package imper

import (
	"context"
	"errors"
	"testing"
)

func TestVeniceZKRouterIsAnHonestStub(t *testing.T) {
	var r ZKRouter = VeniceZKRouter{APIKeyEnv: "VENICE_API_KEY"}
	if r.Implemented() {
		t.Fatal("must not claim to be implemented")
	}
	res, err := r.Route(context.Background(), RouteRequest{SellerURL: "http://x"})
	if !errors.Is(err, ErrZKRoutingNotImplemented) || len(res.Proof) != 0 {
		t.Fatalf("stub must refuse: %v %+v", err, res)
	}
}
