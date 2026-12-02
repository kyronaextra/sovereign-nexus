package prices

import (
	"context"
	"encoding/json"
	"fmt"
	"net/url"
	"strings"
	"time"
)

type gammaMarket struct {
	Question      string          `json:"question"`
	Slug          string          `json:"slug"`
	Outcomes      json.RawMessage `json:"outcomes"`
	OutcomePrices json.RawMessage `json:"outcomePrices"`
	Volume24hr    float64         `json:"volume24hr"`
	Closed        bool            `json:"closed"`
	Active        bool            `json:"active"`
	UpdatedAt     string          `json:"updatedAt"`
}

func (s *Service) polymarketTop(ctx context.Context) []Quote {
	key := "polymarket:top"
	q := s.getOrFetch(ctx, key, SourcePolymarket, "TOP", func(ctx context.Context) (Quote, error) {
		// Packed into a sentinel quote whose Outcomes carry a JSON blob? Better:
		// fetch returns one dummy and we store the list separately. Simpler: fetch
		// all and cache each market plus a list key.
		ms, err := s.fetchGamma(ctx, "/markets?closed=false&order=volume24hr&ascending=false&limit=5")
		if err != nil {
			return Quote{}, err
		}
		if len(ms) == 0 {
			return Quote{}, fmt.Errorf("no open polymarket markets")
		}
		// Store individual markets in cache; return the first as the fetch result
		// and stash the rest after we return... Instead, use a side cache.
		s.storePolymarketList("top", ms)
		// Return a bookmark quote so getOrFetch records source health / TTL.
		return s.marketsToBookmark(ms), nil
	})
	if q.Status == StatusError && !q.Stale {
		return []Quote{q}
	}
	if list := s.loadPolymarketList("top"); len(list) > 0 {
		out := make([]Quote, 0, len(list))
		now := s.now().UTC()
		for _, m := range list {
			qq, err := marketToQuote(m, now)
			if err != nil {
				continue
			}
			qq.Live = q.Live
			qq.Stale = q.Stale
			qq.Status = q.Status
			if q.Stale {
				qq.Detail = q.Detail
				qq.Live = false
			}
			out = append(out, qq)
		}
		if len(out) > 0 {
			return out
		}
	}
	if q.Symbol == "TOP" && q.Status != StatusOK {
		return []Quote{q}
	}
	return nil
}

func (s *Service) polymarketBySlug(ctx context.Context, slug string) []Quote {
	slug = strings.TrimSpace(slug)
	if !validSlug(slug) {
		return []Quote{{
			Source:    SourcePolymarket,
			Symbol:    slug,
			FetchedAt: s.now().UTC(),
			Status:    StatusError,
			Detail:    "invalid polymarket slug",
		}}
	}
	key := "polymarket:slug:" + slug
	q := s.getOrFetch(ctx, key, SourcePolymarket, slug, func(ctx context.Context) (Quote, error) {
		ms, err := s.fetchGamma(ctx, "/markets?slug="+url.QueryEscape(slug))
		if err != nil {
			return Quote{}, err
		}
		if len(ms) == 0 {
			return Quote{
				Source:     SourcePolymarket,
				Symbol:     slug,
				Instrument: slug,
				FetchedAt:  s.now().UTC(),
				Status:     StatusUnavailable,
				Detail:     "no Polymarket market with that slug",
			}, nil
		}
		return marketToQuote(ms[0], s.now().UTC())
	})
	return []Quote{q}
}

type polyList struct {
	markets  []gammaMarket
	storedAt time.Time
}

func (s *Service) storePolymarketList(id string, ms []gammaMarket) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.cache == nil {
		s.cache = map[string]cacheEntry{}
	}
	// Reuse cache map via a dedicated side map.
	if s.polyLists == nil {
		s.polyLists = map[string]polyList{}
	}
	s.polyLists[id] = polyList{markets: ms, storedAt: s.now()}
}

func (s *Service) loadPolymarketList(id string) []gammaMarket {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.polyLists == nil {
		return nil
	}
	return s.polyLists[id].markets
}

func (s *Service) fetchGamma(ctx context.Context, path string) ([]gammaMarket, error) {
	u := strings.TrimRight(s.cfg.PolymarketBase, "/") + path
	body, err := s.getJSON(ctx, u)
	if err != nil {
		return nil, err
	}
	var ms []gammaMarket
	if err := json.Unmarshal(body, &ms); err != nil {
		return nil, fmt.Errorf("polymarket decode: %w", err)
	}
	return ms, nil
}

func (s *Service) marketsToBookmark(ms []gammaMarket) Quote {
	return Quote{
		Source:     SourcePolymarket,
		Symbol:     "TOP",
		Instrument: "Polymarket top by 24h volume",
		FetchedAt:  s.now().UTC(),
		Status:     StatusOK,
	}
}

func marketToQuote(m gammaMarket, now time.Time) (Quote, error) {
	names := parseStringList(m.Outcomes)
	prices := parseStringList(m.OutcomePrices)
	if len(names) == 0 || len(names) != len(prices) {
		return Quote{}, fmt.Errorf("malformed outcomes")
	}
	outcomes := make([]Outcome, len(names))
	for i := range names {
		outcomes[i] = Outcome{Name: names[i], Price: prices[i]}
	}
	q := Quote{
		Source:     SourcePolymarket,
		Symbol:     m.Slug,
		Instrument: m.Question,
		Outcomes:   outcomes,
		FetchedAt:  now,
		Currency:   "probability",
		Detail:     "Polymarket Gamma public market",
	}
	if m.UpdatedAt != "" {
		if t, err := time.Parse(time.RFC3339Nano, m.UpdatedAt); err == nil {
			q.AsOf = stamp(t.UTC())
		} else if t, err := time.Parse(time.RFC3339, m.UpdatedAt); err == nil {
			q.AsOf = stamp(t.UTC())
		}
	}
	if q.AsOf == nil {
		q.AsOf = stamp(now)
	}
	if len(names) == 2 && isYesNo(names[0], names[1]) {
		// Convenience copies, not a second source of truth.
		if strings.EqualFold(names[0], "Yes") {
			q.Price = prices[0] // Yes
		} else {
			q.Price = prices[1]
		}
	}
	if m.Closed {
		q.Detail += " (market marked closed)"
	}
	return q, nil
}

func isYesNo(a, b string) bool {
	x, y := strings.ToLower(a), strings.ToLower(b)
	return (x == "yes" && y == "no") || (x == "no" && y == "yes")
}

func parseStringList(raw json.RawMessage) []string {
	if len(raw) == 0 {
		return nil
	}
	var arr []string
	if json.Unmarshal(raw, &arr) == nil {
		return arr
	}
	var s string
	if json.Unmarshal(raw, &s) == nil {
		_ = json.Unmarshal([]byte(s), &arr)
		return arr
	}
	return nil
}

func validSlug(s string) bool {
	if len(s) == 0 || len(s) > 200 {
		return false
	}
	for _, r := range s {
		if (r >= 'a' && r <= 'z') || (r >= 'A' && r <= 'Z') || (r >= '0' && r <= '9') || r == '-' || r == '_' {
			continue
		}
		return false
	}
	return true
}
