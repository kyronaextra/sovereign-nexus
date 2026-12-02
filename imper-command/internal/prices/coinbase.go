package prices

import (
	"context"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"strings"
	"time"
)

type coinbaseTicker struct {
	Price string `json:"price"`
	Bid   string `json:"bid"`
	Ask   string `json:"ask"`
	Time  string `json:"time"`
}

type coinbaseSpot struct {
	Data struct {
		Amount   string `json:"amount"`
		Base     string `json:"base"`
		Currency string `json:"currency"`
	} `json:"data"`
}

func (s *Service) coinbaseAll(ctx context.Context) []Quote {
	out := make([]Quote, 0, len(CoinbasePairs))
	for _, pair := range CoinbasePairs {
		out = append(out, s.coinbasePair(ctx, pair))
	}
	return out
}

func (s *Service) coinbasePair(ctx context.Context, pair string) Quote {
	key := "coinbase:" + pair
	return s.getOrFetch(ctx, key, SourceCoinbase, pair, func(ctx context.Context) (Quote, error) {
		if pair == "USDC-USD" {
			return s.coinbaseUSDC(ctx)
		}
		return s.coinbaseExchangeTicker(ctx, pair)
	})
}

func (s *Service) coinbaseExchangeTicker(ctx context.Context, pair string) (Quote, error) {
	url := strings.TrimRight(s.cfg.CoinbaseBase, "/") + "/products/" + pair + "/ticker"
	body, err := s.getJSON(ctx, url)
	if err != nil {
		return Quote{}, err
	}
	var t coinbaseTicker
	if err := json.Unmarshal(body, &t); err != nil {
		return Quote{}, fmt.Errorf("coinbase ticker decode: %w", err)
	}
	if t.Price == "" {
		return Quote{}, fmt.Errorf("coinbase ticker missing price")
	}
	q := Quote{
		Source:     SourceCoinbase,
		Symbol:     pair,
		Instrument: "Coinbase Exchange " + pair,
		Price:      t.Price,
		Currency:   "USD",
		Bid:        t.Bid,
		Ask:        t.Ask,
		FetchedAt:  s.now().UTC(),
		Detail:     "Coinbase Exchange public ticker",
	}
	if asOf, err := time.Parse(time.RFC3339Nano, t.Time); err == nil {
		q.AsOf = stamp(asOf.UTC())
	} else if asOf, err := time.Parse(time.RFC3339, t.Time); err == nil {
		q.AsOf = stamp(asOf.UTC())
	} else {
		q.AsOf = stamp(q.FetchedAt)
	}
	return q, nil
}

// coinbaseUSDC tries the Exchange ticker first. There is no USDC-USD product
// on Coinbase Exchange (404 / NotFound as of 2026-12-02). We then use the
// public Coinbase retail spot API and label that clearly — never as an
// Exchange ticker.
func (s *Service) coinbaseUSDC(ctx context.Context) (Quote, error) {
	url := strings.TrimRight(s.cfg.CoinbaseBase, "/") + "/products/USDC-USD/ticker"
	body, status, err := s.getJSONStatus(ctx, url)
	if err == nil && status == http.StatusOK {
		var t coinbaseTicker
		if json.Unmarshal(body, &t) == nil && t.Price != "" {
			q := Quote{
				Source:     SourceCoinbase,
				Symbol:     "USDC-USD",
				Instrument: "Coinbase Exchange USDC-USD",
				Price:      t.Price,
				Currency:   "USD",
				Bid:        t.Bid,
				Ask:        t.Ask,
				FetchedAt:  s.now().UTC(),
				AsOf:       stamp(s.now()),
				Detail:     "Coinbase Exchange public ticker",
			}
			return q, nil
		}
	}
	// Fallback: public spot (api.coinbase.com/v2/prices/USDC-USD/spot).
	spotURL := strings.TrimRight(s.cfg.CoinbaseSpot, "/") + "/v2/prices/USDC-USD/spot"
	spotBody, err := s.getJSON(ctx, spotURL)
	if err != nil {
		return Quote{}, fmt.Errorf("USDC-USD: Exchange has no product and spot fallback failed: %w", err)
	}
	var spot coinbaseSpot
	if err := json.Unmarshal(spotBody, &spot); err != nil || spot.Data.Amount == "" {
		return Quote{}, fmt.Errorf("USDC-USD: Coinbase Exchange has no such product; spot fallback missing price")
	}
	now := s.now().UTC()
	return Quote{
		Source:     SourceCoinbase,
		Symbol:     "USDC-USD",
		Instrument: "Coinbase public spot USDC-USD",
		Price:      spot.Data.Amount,
		Currency:   "USD",
		FetchedAt:  now,
		AsOf:       stamp(now),
		Detail:     "Coinbase Exchange has no USDC-USD product; this is Coinbase's public spot price, not an Exchange ticker",
	}, nil
}

func (s *Service) getJSON(ctx context.Context, url string) ([]byte, error) {
	b, status, err := s.getJSONStatus(ctx, url)
	if err != nil {
		return nil, err
	}
	if status < 200 || status >= 300 {
		return nil, fmt.Errorf("http %d", status)
	}
	return b, nil
}

func (s *Service) getJSONStatus(ctx context.Context, url string) ([]byte, int, error) {
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, url, nil)
	if err != nil {
		return nil, 0, err
	}
	req.Header.Set("Accept", "application/json")
	req.Header.Set("User-Agent", UserAgent)
	resp, err := s.client.Do(req)
	if err != nil {
		return nil, 0, err
	}
	defer resp.Body.Close()
	body, err := io.ReadAll(io.LimitReader(resp.Body, 1<<20))
	if err != nil {
		return nil, resp.StatusCode, err
	}
	return body, resp.StatusCode, nil
}
