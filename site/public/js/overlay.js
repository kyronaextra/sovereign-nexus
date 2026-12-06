(function () {
  "use strict";
  var F = globalThis.JanaFeeds;
  var params = new URLSearchParams(location.search);
  var theme = params.get("theme") === "clear" ? "clear" : "dark";
  document.documentElement.dataset.theme = theme;
  if (params.get("preview") === "1") document.documentElement.dataset.preview = "1";
  var pairs = F.parsePairs(params.get("pairs"), ["BTC-USD", "ETH-USD"]);
  var slugs = F.parseSlugs(params.get("markets"));
  var limit = Math.min(4, Math.max(1, Number(params.get("limit")) || 3));
  var refresh = Math.min(300, Math.max(15, Number(params.get("refresh")) || 30));
  var busy = false;

  function node(tag, attrs, children) {
    var el = document.createElement(tag);
    Object.keys(attrs || {}).forEach(function (key) {
      if (attrs[key] != null) el.setAttribute(key, attrs[key]);
    });
    [].concat(children || []).forEach(function (child) {
      if (child == null) return;
      el.append(child instanceof Node ? child : document.createTextNode(String(child)));
    });
    return el;
  }

  function render(spot, poly) {
    var tickers = document.getElementById("tickers");
    var odds = document.getElementById("odds");
    var state = document.getElementById("state");
    tickers.replaceChildren();
    odds.replaceChildren();
    (spot.pairs || []).forEach(function (row) {
      if (!row.ok) {
        tickers.append(node("div", { class: "ticker" }, [
          node("span", { class: "pair" }, [row.pair]),
          node("span", {}, ["unavailable"]),
        ]));
        return;
      }
      tickers.append(node("div", { class: "ticker" }, [
        node("span", { class: "pair" }, [row.pair]),
        node("b", {}, [F.formatUsd(row.price)]),
      ]));
    });
    if (!poly.ok) {
      odds.append(node("div", { class: "notice", role: "status" }, ["Polymarket data unavailable"]));
    } else if (!poly.events.length) {
      odds.append(node("div", { class: "notice", role: "status" }, ["No Polymarket events returned"]));
    } else {
      poly.events.slice(0, limit).forEach(function (event) {
        var leader = event.leader;
        odds.append(node("div", { class: "odd" }, [
          node("span", { class: "q" }, [event.title]),
          node("b", {}, [leader ? F.formatProb(leader.price) : "—"]),
        ]));
      });
    }
    var times = [spot.fetchedAt, poly.fetchedAt].filter(Boolean).sort();
    var latest = times[times.length - 1];
    document.getElementById("stamp").textContent = latest ? F.formatStamp(latest) : "—";
    var problems = [];
    if (!spot.ok) problems.push("spot unavailable");
    if (!poly.ok) problems.push("odds unavailable");
    state.textContent = problems.length ? problems.join(" · ") : "read-only";
  }

  async function load() {
    if (busy) return;
    busy = true;
    try {
      var results = await Promise.all([
        F.loadCoinbase(pairs),
        F.loadPolymarket({ limit: limit, slugs: slugs }),
      ]);
      render(results[0], results[1]);
    } catch (err) {
      document.getElementById("state").textContent = "data unavailable";
    } finally {
      busy = false;
    }
  }

  load();
  setInterval(load, refresh * 1000);
})();
