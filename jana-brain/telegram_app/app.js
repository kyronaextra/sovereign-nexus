(function () {
  "use strict";
  // Pure static page: no API, no network calls. Data comes from the URL fragment (#d=...) that the JANA bot
  // put there; actions go back through Telegram.WebApp.sendData to the bot. The fragment is never sent to the host.
  var tg = window.Telegram && window.Telegram.WebApp;
  if (tg) { tg.ready(); tg.expand(); }
  var $ = function (id) { return document.getElementById(id); };
  function el(tag, cls, text) { var e = document.createElement(tag); if (cls) e.className = cls; if (text !== undefined) e.textContent = text; return e; }
  function banner(msg) { var b = $("banner"); b.textContent = msg; b.classList.toggle("hidden", !msg); }

  function decode() {
    var m = /(?:^#|&)d=([A-Za-z0-9_-]+)/.exec(location.hash || "");
    if (!m) return null;
    try {
      var b = m[1].replace(/-/g, "+").replace(/_/g, "/"); while (b.length % 4) b += "=";
      var bin = atob(b), bytes = new Uint8Array(bin.length);
      for (var i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
      return JSON.parse(new TextDecoder("utf-8").decode(bytes));
    } catch (e) { return null; }
  }
  function item(lines, glyph) {
    var d = el("div", "item");
    lines.forEach(function (l) { d.appendChild(el("div", l.mono ? "mono tiny" : "", l.t)); });
    if (glyph) d.appendChild(el("div", "glyph", glyph));
    return d;
  }
  function fill(id, nodes, empty) { var box = $(id); box.textContent = ""; if (!nodes.length) box.appendChild(item([{ t: empty }])); nodes.forEach(function (n) { box.appendChild(n); }); }

  function drawQR(box, q) {
    var raw = atob(q.m), n = q.n, ns = "http://www.w3.org/2000/svg";
    var svg = document.createElementNS(ns, "svg");
    svg.setAttribute("viewBox", "0 0 " + (n + 4) + " " + (n + 4)); svg.setAttribute("shape-rendering", "crispEdges");
    var bg = document.createElementNS(ns, "rect"); bg.setAttribute("width", n + 4); bg.setAttribute("height", n + 4); bg.setAttribute("fill", "#fff"); svg.appendChild(bg);
    var path = "";
    for (var i = 0; i < n * n; i++) {
      if ((raw.charCodeAt(i >> 3) >> (7 - (i & 7))) & 1) path += "M" + ((i % n) + 2) + " " + (Math.floor(i / n) + 2) + "h1v1h-1z";
    }
    var p = document.createElementNS(ns, "path"); p.setAttribute("d", path); p.setAttribute("fill", "#000"); svg.appendChild(p);
    box.textContent = ""; box.appendChild(svg);
  }

  var snap = decode();
  if (!snap) {
    banner(tg && tg.initData !== undefined ? "No snapshot yet. Close this and send /app to JANA." : "Open this page from the JANA bot in Telegram (/app).");
    snap = {};
  }
  if (snap.b) { $("bal-token").textContent = snap.b.j; $("bal-eth").textContent = snap.b.e; $("bal-addr").textContent = snap.b.a; }
  else { $("bal-token").textContent = "n/a"; $("bal-eth").textContent = "n/a"; $("bal-addr").textContent = "not configured"; }
  if (snap.s) {
    var box = $("status-lines"); box.textContent = "";
    [["JANUS", snap.s.ja ? "up" : "DOWN"], ["IMPER/HERMES", snap.s.im ? "up" : "DOWN"], ["Settlement", snap.s.st + " (JANUS decides)"],
     ["Caps", snap.s.tx + "/tx, " + snap.s.d + "/day, used " + snap.s.u]].forEach(function (r) { box.appendChild(el("div", "", r[0] + ": " + r[1])); });
  } else { $("status-lines").textContent = "n/a"; }
  if (snap.t) { $("asof").textContent = "Snapshot from JANA at " + new Date(snap.t * 1000).toLocaleTimeString() + ". It does not update by itself."; }
  fill("pay-received", (snap.r || []).map(function (x) { return item([{ t: x[0] + " x402JANA · " + x[1] }, { t: x[2] || "no transfer seen yet", mono: true }]); }), "No requests yet.");
  fill("pay-sent", (snap.x || []).map(function (x) { return item([{ t: x[0] + " → " + x[1] + "… · " + x[2] }], x[3]); }), "No sends yet.");
  fill("pay-ledger", (snap.l || []).map(function (x) { return item([{ t: x[0] }], x[1]); }), "No open parts.");
  if (snap.q) { drawQR($("rx-qr"), snap.q); $("rx-to").textContent = snap.q.to; $("rx-amt").textContent = snap.q.a + " x402JANA (Arbitrum Sepolia)"; $("rx-out").classList.remove("hidden"); $("rx-commit").textContent = ""; }

  document.querySelectorAll("#tabs button").forEach(function (b) {
    b.addEventListener("click", function () {
      document.querySelectorAll("#tabs button").forEach(function (x) { x.classList.toggle("active", x === b); });
      ["balance", "receive", "payments", "send"].forEach(function (t) { $("tab-" + t).classList.toggle("hidden", t !== b.dataset.tab); });
    });
  });

  function toBot(obj) {
    if (!tg || !tg.sendData) { banner("This page only works inside Telegram (opened from the JANA bot's keyboard button)."); return; }
    tg.sendData(JSON.stringify(obj));   // closes the Mini App; the bot answers in the chat
  }
  $("refresh").addEventListener("click", function () { toBot({ a: "refresh" }); });
  $("rx-go").addEventListener("click", function () {
    var v = $("rx-amount").value.trim(); if (!v) { banner("Enter an amount."); return; } toBot({ a: "receive", amount: v });
  });
  $("tx-prepare").addEventListener("click", function () {
    var to = $("tx-to").value.trim(), amt = $("tx-amount").value.trim();
    if (!/^0x[0-9a-fA-F]{40}$/.test(to)) { banner("That is not a valid 0x address."); return; }
    if (!amt) { banner("Enter an amount."); return; }
    toBot({ a: "send", to: to, amount: amt });
  });
})();
