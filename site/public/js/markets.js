(function () {
  "use strict";
  var F = globalThis.JanaFeeds;
  var busy = false;

  function node(tag, attrs, children) {
    var el = document.createElement(tag);
    Object.keys(attrs || {}).forEach(function (key) {
      if (attrs[key] != null) el.setAttribute(key, attrs[key]);
    });
    [].concat(children || []).forEach(function (child) {
      if (child == null || child === false) return;
      el.append(child instanceof Node ? child : document.createTextNode(String(child)));
    });
    return el;
  }

  function notice(kind, title, text) {
    return node("div", { class: "notice " + kind, role: "status" }, [
      node("strong", {}, [title]),
      node("p", { class: "tiny" }, [text]),
    ]);
  }

  function candleSvg(stats, label) {
    var svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    svg.setAttribute("viewBox", "0 0 360 150");
    svg.setAttribute("role", "img");
    svg.setAttribute("aria-label", label);
    if (!stats) return svg;
    var rows = stats.rows;
    var pad = 8;
    var span = (stats.high - stats.low) || 1;
    var slot = (360 - pad * 2) / rows.length;
    function y(v) { return pad + ((stats.high - v) / span) * (150 - pad * 2); }
    rows.forEach(function (row, i) {
      var x = pad + i * slot + slot / 2;
      var up = row.close >= row.open;
      var color = up ? "#9ddecb" : "#e08b78";
      var wick = document.createElementNS("http://www.w3.org/2000/svg", "line");
      wick.setAttribute("x1", x);
      wick.setAttribute("x2", x);
      wick.setAttribute("y1", y(row.high));
      wick.setAttribute("y2", y(row.low));
      wick.setAttribute("stroke", color);
      wick.setAttribute("stroke-width", "1");
      var body = document.createElementNS("http://www.w3.org/2000/svg", "rect");
      var top = y(Math.max(row.open, row.close));
      var bot = y(Math.min(row.open, row.close));
      var bw = Math.max(2, slot * 0.56);
      body.setAttribute("x", x - bw / 2);
      body.setAttribute("y", top);
      body.setAttribute("width", bw);
      body.setAttribute("height", Math.max(1, bot - top));
      body.setAttribute("fill", color);
      svg.append(wick, body);
    });
    return svg;
  }

  function sourceLine(result) {
    var line = node("p", { class: "meta" });
    line.append("Last updated ");
    line.append(node("time", { datetime: result.fetchedAt }, [F.formatStamp(result.fetchedAt)]));
    line.append(" · " + result.source);
    return line;
  }

  function renderPoly(result) {
    var compare = document.getElementById("compare-poly");
    var list = document.getElementById("poly-list");
    compare.replaceChildren(node("h3", {}, ["Prediction-market probabilities"]));
    list.replaceChildren();
    if (!result.ok) {
      compare.append(notice("error", "Data unavailable", result.error));
      list.append(notice("error", "Data unavailable", result.error));
      return;
    }
    compare.append(sourceLine(result));
    if (result.note) compare.append(node("p", { class: "tiny" }, [result.note]));
    if (!result.events.length) {
      compare.append(notice("", "No markets returned", "The source responded without any events."));
      list.append(notice("", "No markets returned", "Nothing to list."));
      return;
    }
    var bars = node("div", { class: "bar-list" });
    result.events.slice(0, 5).forEach(function (event) {
      var leader = event.leader;
      var price = leader ? leader.price : 0;
      var fill = node("span", { class: "bar-fill" });
      fill.style.width = Math.max(2, Math.min(100, price * 100)) + "%";
      bars.append(node("div", {}, [
        node("div", { class: "bar-label" }, [
          node("span", {}, [event.title]),
          node("span", {}, [leader ? leader.label + " " + F.formatProb(leader.price) : "—"]),
        ]),
        node("div", { class: "bar-track", title: "Implied probability" }, [fill]),
      ]));
    });
    compare.append(bars);
    compare.append(node("p", { class: "tiny" }, ["Each bar is the leading implied probability inside that event, from 0% to 100%. It is not a dollar price."]));

    result.events.forEach(function (event) {
      var card = node("article", { class: "card" }, [
        node("h3", {}, [event.title]),
        node("p", { class: "meta" }, [
          "24h volume reported by the source: " + F.formatCompactUsd(event.volume24hr),
        ]),
      ]);
      var outcomeList = node("div", { class: "bar-list" });
      (event.outcomes || []).forEach(function (outcome) {
        var fill = node("span", { class: "bar-fill" });
        fill.style.width = Math.max(2, Math.min(100, outcome.price * 100)) + "%";
        outcomeList.append(node("div", {}, [
          node("div", { class: "bar-label" }, [
            node("span", {}, [outcome.label]),
            node("span", {}, [F.formatProb(outcome.price)]),
          ]),
          node("div", { class: "bar-track" }, [fill]),
        ]));
      });
      card.append(outcomeList);
      card.append(node("p", {}, [
        node("a", {
          href: F.polyHref(event.slug),
          target: "_blank",
          rel: "noopener noreferrer",
        }, ["Polymarket source"]),
      ]));
      list.append(card);
    });
    list.prepend(sourceLine(result));
  }

  function pairCard(row) {
    var card = node("article", { class: "card chart-card" }, [node("h3", {}, [row.pair])]);
    if (!row.ok) {
      card.append(notice("error", "Data unavailable", row.error || "This pair did not load."));
      return card;
    }
    var stats = F.candleStats(row.candles);
    card.append(node("p", {}, [node("strong", {}, [F.formatUsd(row.price)]), " last"]));
    if (row.time) {
      card.append(node("p", { class: "meta" }, [
        "Exchange time ",
        node("time", { datetime: row.time }, [F.formatStamp(row.time)]),
      ]));
    }
    var base = row.pair.split("-")[0];
    if (row.volume != null) {
      var vol = Number(row.volume);
      var shown = Number.isFinite(vol) ? vol.toLocaleString("en-US", { maximumFractionDigits: 2 }) : String(row.volume);
      card.append(node("p", { class: "tiny" }, ["24h base volume reported by the exchange: " + shown + " " + base]));
    }
    card.append(candleSvg(stats, row.pair + " hourly candles for about 48 hours"));
    if (stats) {
      var table = node("table", { class: "data" });
      table.append(node("tbody", {}, [
        node("tr", {}, [node("th", {}, ["Window high"]), node("td", { class: "num" }, [F.formatUsd(stats.high)])]),
        node("tr", {}, [node("th", {}, ["Window low"]), node("td", { class: "num" }, [F.formatUsd(stats.low)])]),
        node("tr", {}, [node("th", {}, ["Last close in the chart"]), node("td", { class: "num" }, [F.formatUsd(stats.last.close)])]),
      ]));
      card.append(node("div", { class: "table-wrap" }, [table]));
    } else {
      card.append(node("p", { class: "tiny" }, ["No candles were returned for this pair."]));
    }
    return card;
  }

  function renderSpot(result) {
    var box = document.getElementById("compare-spot");
    box.replaceChildren(node("h3", {}, ["Spot exchange prices"]));
    if (!result.ok && (!result.pairs || !result.pairs.some(function (row) { return row.ok; }))) {
      box.append(notice("error", "Data unavailable", result.error || "Coinbase data is unavailable."));
      return;
    }
    box.append(sourceLine(result));
    if (result.note) box.append(node("p", { class: "tiny" }, [result.note]));
    if (result.error && result.pairs.some(function (row) { return row.ok; })) {
      box.append(notice("warn", "Partial data", result.error));
    }
    var grid = node("div", { class: "spot-grid" });
    (result.pairs || []).forEach(function (row) { grid.append(pairCard(row)); });
    box.append(grid);
    box.append(node("p", { class: "tiny" }, ["Green candles closed at or above the open. Coral candles closed below it. Prices are US dollars per unit on Coinbase Exchange."]));
  }

  async function load() {
    if (busy) return;
    busy = true;
    var button = document.getElementById("refresh-markets");
    button.disabled = true;
    try {
      var results = await Promise.all([
        F.loadCoinbase(["BTC-USD", "ETH-USD"]),
        F.loadPolymarket({ limit: 6, slugs: [] }),
      ]);
      renderSpot(results[0]);
      renderPoly(results[1]);
      var stamp = results[0].fetchedAt > results[1].fetchedAt ? results[0].fetchedAt : results[1].fetchedAt;
      var page = document.getElementById("page-updated");
      page.dateTime = stamp;
      page.textContent = F.formatStamp(stamp);
    } catch (err) {
      document.getElementById("compare-spot").replaceChildren(notice("error", "Data unavailable", err.message || "Refresh failed."));
    } finally {
      busy = false;
      button.disabled = false;
    }
  }

  document.getElementById("refresh-markets").addEventListener("click", load);
  load();
  setInterval(function () {
    if (!document.hidden) load();
  }, 60000);
})();
