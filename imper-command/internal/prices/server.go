package prices

import (
	"context"
	"encoding/json"
	"log"
	"net"
	"net/http"
	"strings"
	"time"
)

// Handler is the read-only HTTP API (GET /prices, GET /health). No write or trade routes.
func (s *Service) Handler() http.Handler {
	mux := http.NewServeMux()
	mux.HandleFunc("/prices", s.handlePrices)
	mux.HandleFunc("/health", s.handleHealth)
	mux.HandleFunc("/", func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path != "/" {
			http.NotFound(w, r)
			return
		}
		s.handleHealth(w, r)
	})
	return mux
}

func (s *Service) handlePrices(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodGet {
		w.Header().Set("Allow", "GET")
		http.Error(w, "method not allowed; this feed is read-only", http.StatusMethodNotAllowed)
		return
	}
	q := Query{}
	qv := r.URL.Query()
	if slug := strings.TrimSpace(qv.Get("slug")); slug != "" || strings.EqualFold(qv.Get("source"), SourcePolymarket) {
		q.PolymarketSlug = slug
		if q.PolymarketSlug == "" {
			q.PolymarketSlug = strings.TrimSpace(qv.Get("symbol"))
		}
	} else if sym := strings.TrimSpace(qv.Get("symbol")); sym != "" {
		q.Symbol = sym
	} else {
		q.All = true
	}
	ctx, cancel := context.WithTimeout(r.Context(), s.cfg.Timeout+time.Second)
	defer cancel()
	s.writeJSON(w, s.Quotes(ctx, q))
}

func (s *Service) handleHealth(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodGet {
		w.Header().Set("Allow", "GET")
		http.Error(w, "method not allowed; this feed is read-only", http.StatusMethodNotAllowed)
		return
	}
	s.writeJSON(w, Report{
		Health:    s.Health(),
		Generated: s.now().UTC(),
		Trading:   false,
		Note:      "read-only price feed; no trading",
	})
}

func (s *Service) writeJSON(w http.ResponseWriter, v any) {
	w.Header().Set("Content-Type", "application/json; charset=utf-8")
	w.Header().Set("Cache-Control", "no-store")
	w.Header().Set("X-Trading", "disabled")
	enc := json.NewEncoder(w)
	enc.SetIndent("", "  ")
	_ = enc.Encode(v)
}

// Serve starts the loopback HTTP listener. Empty or "off" addresses do nothing.
// A bind failure is logged and ignored unless Config.StrictListen is set, so a
// taken port cannot take down IMPER's gRPC server.
func (s *Service) Serve() error {
	addr := strings.TrimSpace(s.cfg.ListenAddr)
	if addr == "" || strings.EqualFold(addr, "off") {
		return nil
	}
	ln, err := net.Listen("tcp", addr)
	if err != nil {
		if s.cfg.StrictListen {
			return err
		}
		log.Printf("prices: listen %s: %v (read-only feed disabled; IMPER continues)", sanitizeAddr(addr), err)
		return nil
	}
	log.Printf("prices: read-only feed on http://%s (no trading)", ln.Addr().String())
	srv := &http.Server{Handler: s.Handler(), ReadHeaderTimeout: 5 * time.Second}
	err = srv.Serve(ln)
	if err == http.ErrServerClosed {
		return nil
	}
	return err
}

func sanitizeAddr(addr string) string {
	// Log host:port only, never a URL that might include a key.
	if host, port, err := net.SplitHostPort(addr); err == nil {
		return net.JoinHostPort(host, port)
	}
	return "invalid-addr"
}
