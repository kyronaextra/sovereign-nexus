package imper

import "testing"

func TestPaymentRoundTrip(t *testing.T) {
	p := PaymentPayload{X402Version: 1, Scheme: SchemeExact, Network: NetworkArbSep, TxHash: "0xabc", IntentID: "i1", Part: 1, TotalParts: 2, Amount: "8000"}
	h, err := EncodePayment(p)
	if err != nil {
		t.Fatal(err)
	}
	got, err := DecodePayment(h)
	if err != nil || got != p {
		t.Fatalf("%v %+v", err, got)
	}
	if _, err := DecodePayment("!!!"); err == nil {
		t.Fatal("bad header must fail")
	}
}
