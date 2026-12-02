// Mock seller agent for local demos. Accepts any non-empty txHash (no on-chain check).
package main

import (
	"log"
	"net/http"
	"os"
	"strconv"

	"github.com/kyronaextra/sovereign-nexus/imper-command/internal/mockseller"
)

func env(k, d string) string {
	if v := os.Getenv(k); v != "" {
		return v
	}
	return d
}

func main() {
	price, _ := strconv.ParseUint(env("MOCK_SELLER_PRICE_UNITS", "80000"), 10, 64)
	s := &mockseller.Seller{
		Price: price,
		// Placeholder test address; set MOCK_SELLER_PAY_TO to a testnet address you control.
		PayTo: env("MOCK_SELLER_PAY_TO", "0x1111111111111111111111111111111111111111"),
		Token: env("USDC_CONTRACT_ADDRESS", ""),
		Data:  []byte(`{"asset":"traffic_data","segments":[{"id":"I-5N","speed_mph":41},{"id":"SR-99","speed_mph":null}],"note":"  mock  "}`),
	}
	addr := env("MOCK_SELLER_ADDR", "0.0.0.0:8402")
	log.Printf("mock seller on %s price=%d", addr, price)
	log.Fatal(http.ListenAndServe(addr, s))
}
