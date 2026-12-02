package prices

// Robinhood is not connected. Official crypto quotes require a signed-in
// Robinhood Crypto Trading API key (docs.robinhood.com/crypto/trading: every
// market-data call needs x-api-key, x-signature, and x-timestamp).
//
// A 2026-12-02 no-auth probe found:
//   - GET api.robinhood.com/quotes/?symbols=BTC  → an equity named "BTC", not Bitcoin.
//   - GET api.robinhood.com/marketdata/forex/quotes/BTCUSD/ returned a BTC mark
//     price, but that path is undocumented and is not an official public API.
// We do not call unofficial endpoints (no scraping, no login, no bot-detection
// risk). Status is always needs_connector; this quote is never live.

const robinhoodDetail = "needs connector/account: official Robinhood crypto quotes require a signed API key; not connected. No unofficial endpoints are used."

func robinhoodHealth() SourceHealth {
	return SourceHealth{
		Source: SourceRobinhood,
		Status: StatusNeedsConnector,
		Detail: robinhoodDetail,
	}
}

func (s *Service) robinhoodQuote() Quote {
	return Quote{
		Source:     SourceRobinhood,
		Symbol:     "ROBINHOOD",
		Instrument: "Robinhood crypto",
		FetchedAt:  s.now().UTC(),
		Live:       false,
		Stale:      false,
		Status:     StatusNeedsConnector,
		Detail:     robinhoodDetail,
	}
}
