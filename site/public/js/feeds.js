/* Read-only market reads. No orders, no keys, no wallet calls. */
(function (root) {
  "use strict";

  var COINBASE = "https://api.exchange.coinbase.com";
  var GAMMA = "https://gamma-api.polymarket.com";

  function esc(value) {
    return String(value == null ? "" : value).replace(/[&<>"']/g, function (c) {
      return { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c];
    });
  }

  function safeBase(value) {
    var raw = String(value || "").trim();
    if (!raw) return "";
    try {
      var url = new URL(raw);
      var local = url.hostname === "localhost" || url.hostname === "127.0.0.1";
      if (url.protocol !== "https:" && !(url.protocol === "http:" && local)) return "";
      if (url.username || url.password) return "";
      var path = url.pathname.replace(/\/$/, "");
      return url.origin + path;
    } catch (err) {
      return "";
    }
  }

  function hermesBase() {
    var cfg = root.JANAX402 || {};
    return safeBase(cfg.hermesBaseUrl);
  }

  function isoNoMs(date) {
    return date.toISOString().replace(/\.\d{3}Z$/, "Z");
  }

  function parseList(value) {
    if (Array.isArray(value)) return value;
    if (typeof value === "string") {
      try {
        var parsed = JSON.parse(value);
        return Array.isArray(parsed) ? parsed : [];
      } catch (err) {
        return [];
      }
    }
    return [];
  }

  function asNumber(value) {
    var n = Number(value);
    return Number.isFinite(n) ? n : null;
  }

  function formatUsd(value) {
    var n = Number(value);
    if (!Number.isFinite(n)) return "—";
    return new Intl.NumberFormat("en-US", {
      style: "currency",
      currency: "USD",
      maximumFractionDigits: n >= 1000 ? 0 : 2,
    }).format(n);
  }

  function formatCompactUsd(value) {
    var n = Number(value);
    if (!Number.isFinite(n)) return "—";
    var abs = Math.abs(n);
    if (abs >= 1e9) return "$" + (n / 1e9).toFixed(1) + "B";
    if (abs >= 1e6) return "$" + (n / 1e6).toFixed(1) + "M";
    if (abs >= 1e3) return "$" + (n / 1e3).toFixed(1) + "k";
    return "$" + n.toFixed(0);
  }

  function formatProb(price) {
    var n = Number(price);
    if (!Number.isFinite(n)) return "—";
    var pct = n * 100;
    if (pct >= 10) return pct.toFixed(1) + "%";
    return pct.toFixed(2) + "%";
  }

  function formatStamp(iso) {
    var d = new Date(iso);
    if (Number.isNaN(d.getTime())) return "—";
    return new Intl.DateTimeFormat(undefined, {
      hour: "numeric",
      minute: "2-digit",
      second: "2-digit",
      timeZoneName: "short",
    }).format(d);
  }

  async function fetchJson(url, timeoutMs) {
    var ctrl = typeof AbortSignal !== "undefined" && AbortSignal.timeout
      ? { signal: AbortSignal.timeout(timeoutMs || 12000) }
      : {};
    var res = await fetch(url, Object.assign({ headers: { Accept: "application/json" } }, ctrl));
    if (!res.ok) throw new Error("HTTP " + res.status);
    return res.json();
  }

  function asEvents(data) {
    if (Array.isArray(data)) return data;
    if (data && Array.isArray(data.events)) return data.events;
    return [];
  }

  function summarizeEvent(event) {
    if (!event || typeof event !== "object") return null;
    if (Array.isArray(event.outcomes) && event.outcomes[0] && typeof event.outcomes[0] === "object") {
      var simple = event.outcomes.map(function (row) {
        return { label: String(row.label || "Outcome"), price: asNumber(row.price) };
      }).filter(function (row) { return row.price != null; });
      simple.sort(function (a, b) { return b.price - a.price; });
      return {
        title: String(event.title || "Untitled market"),
        slug: String(event.slug || ""),
        volume24hr: asNumber(event.volume24hr),
        outcomes: simple.slice(0, 4),
        leader: simple[0] || null,
      };
    }
    var markets = Array.isArray(event.markets) ? event.markets : [];
    var rows = markets.map(function (market) {
      var names = parseList(market.outcomes).map(String);
      var prices = parseList(market.outcomePrices).map(asNumber);
      var yesIdx = names.findIndex(function (name) { return name.toLowerCase() === "yes"; });
      var price = yesIdx >= 0 ? prices[yesIdx] : prices[0];
      var label = market.groupItemTitle || (yesIdx >= 0 ? "Yes" : (names[0] || "Outcome"));
      return { label: String(label), price: price, question: String(market.question || "") };
    }).filter(function (row) { return row.price != null; });
    rows.sort(function (a, b) { return b.price - a.price; });
    return {
      title: String(event.title || event.question || "Untitled market"),
      slug: String(event.slug || ""),
      volume24hr: asNumber(event.volume24hr != null ? event.volume24hr : event.volume),
      outcomes: rows.slice(0, 4),
      leader: rows[0] || null,
    };
  }

  function polyHref(slug) {
    if (!/^[a-z0-9-]{1,180}$/i.test(slug || "")) return "https://polymarket.com";
    return "https://polymarket.com/event/" + slug;
  }

  function normalizeCandles(candles) {
    if (!Array.isArray(candles)) return [];
    return candles.map(function (row) {
      if (!Array.isArray(row) || row.length < 5) return null;
      var time = Number(row[0]);
      if (time < 1e12) time *= 1000;
      return {
        time: time,
        low: Number(row[1]),
        high: Number(row[2]),
        open: Number(row[3]),
        close: Number(row[4]),
        volume: Number(row[5]),
      };
    }).filter(function (row) {
      return row && [row.low, row.high, row.open, row.close].every(Number.isFinite);
    }).sort(function (a, b) { return a.time - b.time; });
  }

  function candleStats(candles) {
    var rows = normalizeCandles(candles).slice(-36);
    if (!rows.length) return null;
    var last = rows[rows.length - 1];
    var high = Math.max.apply(null, rows.map(function (row) { return row.high; }));
    var low = Math.min.apply(null, rows.map(function (row) { return row.low; }));
    return { rows: rows, last: last, high: high, low: low };
  }

  async function loadPair(pair) {
    var end = new Date();
    var start = new Date(end.getTime() - 48 * 3600 * 1000);
    var query = new URLSearchParams({
      granularity: "3600",
      start: isoNoMs(start),
      end: isoNoMs(end),
    });
    var product = encodeURIComponent(pair);
    var ticker = await fetchJson(COINBASE + "/products/" + product + "/ticker");
    var candles = await fetchJson(COINBASE + "/products/" + product + "/candles?" + query.toString());
    if (!Array.isArray(candles)) throw new Error("Unexpected candle payload");
    return {
      pair: pair,
      price: ticker.price,
      time: ticker.time,
      volume: ticker.volume,
      candles: candles,
      source: "coinbase",
    };
  }

  function parsePairs(value, fallback) {
    var items = String(value || "").split(",").map(function (part) {
      return part.trim().toUpperCase();
    }).filter(function (part) {
      return /^[A-Z0-9]{2,10}-[A-Z0-9]{2,10}$/.test(part);
    });
    var unique = [];
    items.forEach(function (part) {
      if (unique.indexOf(part) === -1) unique.push(part);
    });
    unique = unique.slice(0, 3);
    return unique.length ? unique : fallback.slice();
  }

  function parseSlugs(value) {
    var items = String(value || "").split(",").map(function (part) {
      return part.trim().toLowerCase();
    }).filter(function (part) {
      return /^[a-z0-9-]{1,180}$/.test(part);
    });
    var unique = [];
    items.forEach(function (part) {
      if (unique.indexOf(part) === -1) unique.push(part);
    });
    return unique.slice(0, 6);
  }

  async function loadHermes() {
    var base = hermesBase();
    if (!base) return null;
    return fetchJson(base + "/prices");
  }

  function hermesPairs(payload, pairs) {
    var book = payload && payload.coinbase ? payload.coinbase : null;
    if (!book) return [];
    return pairs.map(function (pair) {
      var row = book[pair];
      if (!row) return { pair: pair, ok: false, error: "Missing from HERMES /prices" };
      return {
        pair: pair,
        ok: true,
        price: row.price,
        time: row.time || payload.updatedAt,
        volume: row.volume,
        candles: row.candles || [],
        source: "hermes",
      };
    });
  }

  async function loadCoinbase(pairs) {
    var settled = await Promise.all(pairs.map(function (pair) {
      return loadPair(pair).then(
        function (row) { return Object.assign({ ok: true }, row); },
        function (err) { return { pair: pair, ok: false, error: err.message || "Request failed" }; }
      );
    }));
    var failed = settled.filter(function (row) { return !row.ok; });
    if (!failed.length) {
      return { ok: true, source: "coinbase", fetchedAt: new Date().toISOString(), pairs: settled };
    }
    try {
      var hermes = await loadHermes();
      if (hermes) {
        var filled = hermesPairs(hermes, pairs);
        if (filled.some(function (row) { return row.ok; })) {
          return {
            ok: true,
            source: "hermes",
            fetchedAt: hermes.updatedAt || new Date().toISOString(),
            pairs: filled,
            note: "Public Coinbase data did not load. Showing the configured HERMES /prices feed.",
          };
        }
      }
    } catch (err) {
      return {
        ok: false,
        source: "hermes",
        fetchedAt: new Date().toISOString(),
        pairs: settled,
        error: "HERMES /prices did not respond.",
      };
    }
    return {
      ok: false,
      source: hermesBase() ? "hermes" : "coinbase",
      fetchedAt: new Date().toISOString(),
      pairs: settled,
      error: hermesBase()
        ? "Coinbase and the HERMES feed are both unavailable."
        : "Coinbase data is unavailable from this browser. No HERMES feed URL is configured.",
    };
  }

  async function loadPolymarket(options) {
    var limit = options.limit || 6;
    var slugs = options.slugs || [];
    try {
      var events = [];
      if (slugs.length) {
        var batches = await Promise.all(slugs.map(function (slug) {
          return fetchJson(GAMMA + "/events?slug=" + encodeURIComponent(slug)).catch(function () { return []; });
        }));
        batches.forEach(function (batch) { events = events.concat(asEvents(batch)); });
      } else {
        var data = await fetchJson(
          GAMMA + "/events?limit=" + limit + "&active=true&closed=false&order=volume24hr&ascending=false"
        );
        events = asEvents(data);
        if (!events.length) {
          var keyset = await fetchJson(
            GAMMA + "/events/keyset?limit=" + limit + "&active=true&closed=false&order=volume24hr&ascending=false"
          );
          events = asEvents(keyset);
        }
      }
      return {
        ok: true,
        source: "polymarket",
        fetchedAt: new Date().toISOString(),
        events: events.map(summarizeEvent).filter(Boolean),
      };
    } catch (err) {
      try {
        var hermes = await loadHermes();
        var list = hermes && Array.isArray(hermes.polymarket) ? hermes.polymarket : null;
        if (list) {
          return {
            ok: true,
            source: "hermes",
            fetchedAt: (hermes && hermes.updatedAt) || new Date().toISOString(),
            events: list.map(summarizeEvent).filter(Boolean),
            note: "Public Polymarket data did not load. Showing the configured HERMES /prices feed.",
          };
        }
      } catch (ignore) {
        return {
          ok: false,
          source: "hermes",
          fetchedAt: new Date().toISOString(),
          events: [],
          error: "HERMES /prices did not respond.",
        };
      }
      return {
        ok: false,
        source: hermesBase() ? "hermes" : "polymarket",
        fetchedAt: new Date().toISOString(),
        events: [],
        error: hermesBase()
          ? "Polymarket and the HERMES feed are both unavailable."
          : "Polymarket data is unavailable from this browser. No HERMES feed URL is configured.",
      };
    }
  }

  root.JanaFeeds = {
    esc: esc,
    safeBase: safeBase,
    formatUsd: formatUsd,
    formatCompactUsd: formatCompactUsd,
    formatProb: formatProb,
    formatStamp: formatStamp,
    summarizeEvent: summarizeEvent,
    polyHref: polyHref,
    normalizeCandles: normalizeCandles,
    candleStats: candleStats,
    parsePairs: parsePairs,
    parseSlugs: parseSlugs,
    loadCoinbase: loadCoinbase,
    loadPolymarket: loadPolymarket,
  };
})(typeof globalThis !== "undefined" ? globalThis : this);
