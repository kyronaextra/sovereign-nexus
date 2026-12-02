/* Read-only x402JANA tracker. Replays Transfer logs. Never sends a transaction. */
(function (root) {
  "use strict";

  var TRANSFER = "0xddf252ad1be2c89b69c2b068fc378daa952ba7f163c4a11628f55a4df523b3ef";
  var ZERO = "0x0000000000000000000000000000000000000000";
  var CHUNK = 2000000;
  var MAX_CHUNKS = 20;
  var MAX_CALLS = 40;

  function isZero(addr) {
    return String(addr || "").toLowerCase() === ZERO;
  }

  function normAddr(addr) {
    return String(addr || "").toLowerCase();
  }

  function isAddr(addr) {
    return /^0x[0-9a-f]{40}$/.test(normAddr(addr));
  }

  function shortAddr(addr) {
    var a = normAddr(addr);
    if (isZero(a)) return "Zero address";
    if (!isAddr(a)) return String(addr || "");
    return a.slice(0, 6) + "…" + a.slice(-4);
  }

  function endpointLabel(addr, role) {
    if (isZero(addr)) return role === "from" ? "Mint" : "Burn";
    return shortAddr(addr);
  }

  function decodeAbiString(hex) {
    var h = String(hex || "").replace(/^0x/, "");
    if (h.length < 128) return "";
    var len = Number(BigInt("0x" + h.slice(64, 128)));
    if (!Number.isFinite(len) || len < 0 || len > 128) return "";
    var data = h.slice(128, 128 + len * 2);
    var out = "";
    for (var i = 0; i < data.length; i += 2) {
      out += String.fromCharCode(parseInt(data.slice(i, i + 2), 16));
    }
    return out;
  }

  function formatUnits(raw, decimals) {
    var value = BigInt(raw);
    var neg = value < 0n;
    if (neg) value = -value;
    var base = 10n ** BigInt(decimals);
    var whole = value / base;
    var frac = value % base;
    var fracStr = frac.toString().padStart(decimals, "0").replace(/0+$/, "");
    var wholeStr = whole.toString().replace(/\B(?=(\d{3})+(?!\d))/g, ",");
    return (neg ? "−" : "") + (fracStr ? wholeStr + "." + fracStr : wholeStr);
  }

  function formatPercent(balance, supply) {
    if (supply <= 0n) return "—";
    if (balance <= 0n) return "0%";
    var scaled = (balance * 10000000000n) / supply;
    var pct = Number(scaled) / 1e8;
    if (pct >= 1) return pct.toFixed(4).replace(/0+$/, "").replace(/\.$/, "") + "%";
    if (pct >= 0.0001) return pct.toFixed(6).replace(/0+$/, "").replace(/\.$/, "") + "%";
    return pct.toFixed(8).replace(/0+$/, "").replace(/\.$/, "") + "%";
  }

  function topicAddress(topic) {
    var hex = String(topic || "");
    if (hex.length < 42) return ZERO;
    return normAddr("0x" + hex.slice(-40));
  }

  function decodeLog(log) {
    if (!log || !Array.isArray(log.topics) || log.topics.length < 3) return null;
    if (String(log.topics[0]).toLowerCase() !== TRANSFER) return null;
    var value;
    try { value = BigInt(log.data); } catch (err) { return null; }
    return {
      from: topicAddress(log.topics[1]),
      to: topicAddress(log.topics[2]),
      value: value,
      block: Number(BigInt(log.blockNumber)),
      tx: String(log.transactionHash || ""),
      logIndex: Number(log.logIndex == null ? 0 : BigInt(log.logIndex)),
      time: null,
    };
  }

  function fromEtherscan(row, decimalsHint) {
    var decimals = Number(row.tokenDecimal);
    if (!Number.isFinite(decimals)) decimals = decimalsHint;
    return {
      from: normAddr(row.from),
      to: normAddr(row.to),
      value: BigInt(row.value),
      block: Number(row.blockNumber),
      tx: String(row.hash || ""),
      logIndex: Number(row.transactionIndex || 0) * 1000 + Number(row.nonce || 0),
      time: Number(row.timeStamp),
      decimals: decimals,
    };
  }

  function applyTransfers(transfers) {
    var balances = new Map();
    transfers.forEach(function (tx) {
      if (!isZero(tx.from)) balances.set(tx.from, (balances.get(tx.from) || 0n) - tx.value);
      if (!isZero(tx.to)) balances.set(tx.to, (balances.get(tx.to) || 0n) + tx.value);
    });
    var holders = [];
    balances.forEach(function (balance, addr) {
      if (balance > 0n) holders.push({ address: addr, balance: balance });
    });
    holders.sort(function (a, b) { return a.balance > b.balance ? -1 : a.balance < b.balance ? 1 : 0; });
    var sum = holders.reduce(function (acc, row) { return acc + row.balance; }, 0n);
    return { balances: balances, holders: holders, sum: sum };
  }

  function visualWeight(raw, decimals) {
    var tokens = Number(raw) / Math.pow(10, decimals);
    if (!Number.isFinite(tokens) || tokens <= 0) return 0.4;
    return Math.log10(tokens + 1) + 0.4;
  }

  function buildGraph(transfers, topN, decimals) {
    var volume = new Map();
    var edges = new Map();
    var selfCount = 0;
    transfers.forEach(function (tx) {
      if (tx.from === tx.to) {
        selfCount += 1;
        return;
      }
      var key = tx.from + ">" + tx.to;
      edges.set(key, (edges.get(key) || 0n) + tx.value);
      if (!isZero(tx.from)) volume.set(tx.from, (volume.get(tx.from) || 0n) + tx.value);
      if (!isZero(tx.to)) volume.set(tx.to, (volume.get(tx.to) || 0n) + tx.value);
    });
    var ranked = Array.from(volume.entries()).sort(function (a, b) {
      return a[1] > b[1] ? -1 : a[1] < b[1] ? 1 : 0;
    });
    var keep = new Set(ranked.slice(0, topN).map(function (row) { return row[0]; }));
    var OTHER = "other";
    var merged = new Map();
    edges.forEach(function (value, key) {
      var parts = key.split(">");
      var from = isZero(parts[0]) || keep.has(parts[0]) ? parts[0] : OTHER;
      var to = isZero(parts[1]) || keep.has(parts[1]) ? parts[1] : OTHER;
      if (from === to) return;
      var next = from + ">" + to;
      merged.set(next, (merged.get(next) || 0n) + value);
    });
    var links = [];
    merged.forEach(function (value, key) {
      var parts = key.split(">");
      links.push({
        from: parts[0],
        to: parts[1],
        value: value,
        weight: visualWeight(value, decimals),
      });
    });
    links.sort(function (a, b) { return b.weight - a.weight; });
    return { links: links, selfCount: selfCount, kept: keep.size, other: ranked.length > topN };
  }

  function layoutGraph(links) {
    var leftMap = new Map();
    var rightMap = new Map();
    links.forEach(function (link) {
      if (!leftMap.has(link.from)) leftMap.set(link.from, { id: link.from, role: "from", weight: 0, links: [] });
      if (!rightMap.has(link.to)) rightMap.set(link.to, { id: link.to, role: "to", weight: 0, links: [] });
      leftMap.get(link.from).weight += link.weight;
      rightMap.get(link.to).weight += link.weight;
    });
    var left = Array.from(leftMap.values());
    var right = Array.from(rightMap.values());
    function place(nodes, x) {
      var total = nodes.reduce(function (sum, node) { return sum + node.weight; }, 0) || 1;
      var gap = 12;
      var inner = Math.max(180, nodes.length * 46);
      var y = 28;
      nodes.forEach(function (node) {
        var h = Math.max(28, (node.weight / total) * (inner - gap * Math.max(0, nodes.length - 1)));
        node.x = x;
        node.y = y;
        node.h = h;
        node.cursor = y;
        y += h + gap;
      });
      return y + 16;
    }
    var height = Math.max(place(left, 8), place(right, 470));
    links.forEach(function (link) {
      var source = leftMap.get(link.from);
      var target = rightMap.get(link.to);
      var sh = Math.max(8, (link.weight / source.weight) * source.h);
      var th = Math.max(8, (link.weight / target.weight) * target.h);
      link.y1 = source.cursor;
      link.y2 = target.cursor;
      link.h = Math.min(sh, th);
      source.cursor += link.h;
      target.cursor += link.h;
    });
    return { left: left, right: right, links: links, height: height, width: 680 };
  }

  function classifyRpcError(err) {
    var msg = String(err && err.message ? err.message : err).toLowerCase();
    if (msg.includes("beyond current head") || msg.includes("after last accepted")) return "head";
    if (msg.includes("more than") || msg.includes("too many") || msg.includes("query returned") || msg.includes("too wide") || msg.includes("exceed") || msg.includes("response size")) return "wide";
    return "other";
  }

  async function rpcCall(url, method, params) {
    var res = await fetch(url, {
      method: "POST",
      headers: { "Content-Type": "application/json", Accept: "application/json" },
      body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: method, params: params }),
      signal: AbortSignal.timeout(20000),
    });
    if (!res.ok) throw new Error("RPC HTTP " + res.status);
    var body = await res.json();
    if (body.error) throw new Error(body.error.message || "RPC error");
    return body.result;
  }

  async function getLogsRange(url, token, from, to, state) {
    if (state.logs.length > 5000 || state.calls >= MAX_CALLS) {
      state.incomplete = true;
      return;
    }
    if (to < from) return;
    state.calls += 1;
    try {
      var raw = await rpcCall(url, "eth_getLogs", [{
        address: token,
        fromBlock: "0x" + from.toString(16),
        toBlock: "0x" + to.toString(16),
        topics: [TRANSFER],
      }]);
      (raw || []).forEach(function (log) {
        var row = decodeLog(log);
        if (row) state.logs.push(row);
      });
    } catch (err) {
      var kind = classifyRpcError(err);
      if (kind === "head") {
        var latest = Number(BigInt(await rpcCall(url, "eth_blockNumber", [])));
        if (latest < to) return getLogsRange(url, token, Math.min(from, latest), latest, state);
      }
      if (kind === "wide" && to - from > 20000) {
        var mid = from + Math.floor((to - from) / 2);
        await getLogsRange(url, token, mid + 1, to, state);
        await getLogsRange(url, token, from, mid, state);
        return;
      }
      throw err;
    }
  }

  async function scanLogs(url, token) {
    var latest = Number(BigInt(await rpcCall(url, "eth_blockNumber", [])));
    var state = { logs: [], calls: 0, incomplete: false };
    var cursor = latest;
    var emptyAfter = 0;
    var chunks = 0;
    var floor = Math.max(0, latest - CHUNK * MAX_CHUNKS);
    while (cursor > floor && chunks < MAX_CHUNKS && !state.incomplete) {
      var from = Math.max(floor, cursor - CHUNK + 1);
      var before = state.logs.length;
      await getLogsRange(url, token, from, cursor, state);
      chunks += 1;
      if (state.logs.length > before) emptyAfter = 0;
      else if (before > 0) {
        emptyAfter += 1;
        if (emptyAfter >= 1) break;
      }
      cursor = from - 1;
    }
    if (chunks >= MAX_CHUNKS && cursor > 0 && emptyAfter < 1 && state.logs.length) state.incomplete = true;
    var seen = new Set();
    var unique = [];
    state.logs.forEach(function (row) {
      var key = row.tx + ":" + row.logIndex + ":" + row.from + ":" + row.to + ":" + row.value.toString();
      if (seen.has(key)) return;
      seen.add(key);
      unique.push(row);
    });
    unique.sort(function (a, b) {
      if (a.block !== b.block) return a.block - b.block;
      return a.logIndex - b.logIndex;
    });
    return { latest: latest, logs: unique, incomplete: state.incomplete, chunks: chunks, calls: state.calls };
  }

  function apiKey() {
    var cfg = (root.JANAX402 && root.JANAX402.etherscanApiKey) || "";
    var stored = "";
    try { stored = localStorage.getItem("janax402.etherscanApiKey") || ""; } catch (err) { stored = ""; }
    var key = String(stored || cfg).trim();
    if (!/^[A-Za-z0-9]{8,80}$/.test(key)) return "";
    return key;
  }

  async function fetchEtherscan(key, token) {
    var rows = [];
    for (var page = 1; page <= 5; page += 1) {
      var url = new URL("https://api.etherscan.io/v2/api");
      url.searchParams.set("chainid", "421614");
      url.searchParams.set("module", "account");
      url.searchParams.set("action", "tokentx");
      url.searchParams.set("contractaddress", token);
      url.searchParams.set("page", String(page));
      url.searchParams.set("offset", "1000");
      url.searchParams.set("sort", "asc");
      url.searchParams.set("apikey", key);
      var res = await fetch(url, { headers: { Accept: "application/json" }, signal: AbortSignal.timeout(20000) });
      if (!res.ok) throw new Error("Etherscan HTTP " + res.status);
      var body = await res.json();
      if (body.message === "No transactions found") break;
      if (!Array.isArray(body.result)) {
        throw new Error(typeof body.result === "string" ? body.result : "Etherscan request failed");
      }
      rows = rows.concat(body.result);
      if (body.result.length < 1000) break;
    }
    return rows.map(function (row) { return fromEtherscan(row, 6); });
  }

  function traceWallet(transfers, address) {
    var addr = normAddr(address);
    var incoming = 0n;
    var outgoing = 0n;
    var rows = [];
    var peers = new Map();
    transfers.forEach(function (tx) {
      var inn = tx.to === addr;
      var out = tx.from === addr;
      if (!inn && !out) return;
      rows.push(tx);
      if (inn && tx.from !== addr) {
        incoming += tx.value;
        peers.set(tx.from, (peers.get(tx.from) || 0n) + tx.value);
      }
      if (out && tx.to !== addr) {
        outgoing += tx.value;
        peers.set(tx.to, (peers.get(tx.to) || 0n) + tx.value);
      }
    });
    return { incoming: incoming, outgoing: outgoing, rows: rows, peers: peers };
  }

  root.JanaTracker = {
    ZERO: ZERO,
    isAddr: isAddr,
    isZero: isZero,
    normAddr: normAddr,
    shortAddr: shortAddr,
    endpointLabel: endpointLabel,
    decodeAbiString: decodeAbiString,
    formatUnits: formatUnits,
    formatPercent: formatPercent,
    decodeLog: decodeLog,
    applyTransfers: applyTransfers,
    buildGraph: buildGraph,
    layoutGraph: layoutGraph,
    traceWallet: traceWallet,
    classifyRpcError: classifyRpcError,
  };

  if (typeof document === "undefined" || !document.getElementById("tracker-app")) return;

  var TOKEN = root.JANAX402.token.address;
  var app = document.getElementById("tracker-app");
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

  function notice(kind, title, text) {
    return node("div", { class: "notice " + (kind || ""), role: "status" }, [
      node("strong", {}, [title]),
      node("p", { class: "tiny" }, [text]),
    ]);
  }

  function addrLink(addr, role) {
    var label = role ? endpointLabel(addr, role) : shortAddr(addr);
    if (isZero(addr)) return node("span", {}, [label]);
    var href = "https://sepolia.arbiscan.io/address/" + normAddr(addr);
    return node("a", { href: href, target: "_blank", rel: "noopener noreferrer", title: normAddr(addr) }, [label]);
  }

  function copyBtn(addr) {
    return node("button", { type: "button", class: "button secondary compact", "data-copy": normAddr(addr) }, ["Copy"]);
  }

  function stamp(unix) {
    if (!unix) return "time unavailable";
    try {
      return new Intl.DateTimeFormat(undefined, {
        year: "numeric",
        month: "short",
        day: "numeric",
        hour: "numeric",
        minute: "2-digit",
        timeZoneName: "short",
      }).format(new Date(unix * 1000));
    } catch (err) {
      return new Date(unix * 1000).toISOString();
    }
  }

  function renderSupply(model) {
    var box = document.getElementById("supply");
    box.replaceChildren();
    var grid = node("div", { class: "supply-grid" });
    [
      ["Total supply", formatUnits(model.supply, model.decimals) + " " + model.symbol],
      ["Indexed holders", String(model.holders.length)],
      ["Transfers read", String(model.transfers.length)],
    ].forEach(function (pair) {
      grid.append(node("div", { class: "stat" }, [
        node("span", {}, [pair[0]]),
        node("strong", {}, [pair[1]]),
      ]));
    });
    box.append(grid);
    var when = node("p", { class: "meta" });
    var time = node("time", { datetime: model.fetchedAt }, [root.JanaFeeds.formatStamp(model.fetchedAt)]);
    when.append("Last updated ", time, " · source: " + model.source);
    if (model.block) when.append(" · head block " + model.block.toLocaleString("en-US"));
    box.append(when);
    if (model.incomplete) {
      box.append(notice("warn", "Index is incomplete", "The public RPC limit was reached before an empty older range confirmed the full history. Shares can be wrong until a fuller read succeeds."));
    } else if (model.sum !== model.supply) {
      box.append(notice("warn", "Replay does not match total supply", "Sum of positive balances reconstructed from Transfer events differs from totalSupply(). Treat the holder list as incomplete."));
    } else {
      box.append(notice("", "Replay matches total supply", "Holder balances were computed only by replaying Transfer events. They are testnet balances with no real-world value."));
    }
  }

  function renderHolders(model) {
    var box = document.getElementById("holders");
    box.replaceChildren();
    if (!model.holders.length) {
      box.append(notice("", "No holders in this index", "No positive balances were reconstructed from the transfers that were read."));
      return;
    }
    var table = node("table", { class: "data" });
    table.append(node("thead", {}, [node("tr", {}, [
      node("th", {}, ["Address"]),
      node("th", { class: "num" }, ["Balance"]),
      node("th", { class: "num" }, ["Share of supply"]),
    ])]));
    var body = node("tbody");
    model.holders.slice(0, 20).forEach(function (row) {
      var pct = formatPercent(row.balance, model.supply);
      var bar = node("span", { class: "bar-fill" });
      var ratio = model.supply > 0n ? Number((row.balance * 10000n) / model.supply) / 100 : 0;
      bar.style.width = Math.max(1.5, Math.min(100, ratio)) + "%";
      body.append(node("tr", {}, [
        node("td", {}, [addrLink(row.address), " ", copyBtn(row.address)]),
        node("td", { class: "num" }, [formatUnits(row.balance, model.decimals)]),
        node("td", { class: "num" }, [pct, bar.parentNode ? "" : ""]),
      ]));
      body.lastChild.lastChild.append(node("div", { class: "bar-track" }, [bar]));
    });
    table.append(body);
    box.append(node("div", { class: "table-wrap" }, [table]));
    if (model.holders.length > 20) {
      box.append(node("p", { class: "tiny" }, ["Showing the 20 largest reconstructed balances of " + model.holders.length + "."]));
    }
  }

  function renderGraph(model) {
    var box = document.getElementById("flow");
    box.replaceChildren();
    var topN = Number(document.getElementById("topn").value || 8);
    var graph = buildGraph(model.transfers, topN, model.decimals);
    box.append(node("p", { class: "tiny" }, [
      "Ribbon thickness is logarithmic so smaller testnet transfers stay visible. The table lists exact token amounts. A wallet that both sends and receives appears on each side.",
    ]));
    if (graph.selfCount) {
      box.append(node("p", { class: "tiny" }, [graph.selfCount + " self-transfer" + (graph.selfCount === 1 ? "" : "s") + " omitted from the diagram. They do not change a balance."]));
    }
    if (!graph.links.length) {
      box.append(notice("", "No wallet-to-wallet flow", "The indexed transfers do not include a movement between two different addresses."));
      return;
    }
    var layout = layoutGraph(graph.links);
    var svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    svg.setAttribute("viewBox", "0 0 " + layout.width + " " + Math.max(layout.height, 160));
    svg.setAttribute("role", "img");
    svg.setAttribute("aria-label", "Log-scaled flow of x402JANA transfers between shortened testnet addresses");
    var focus = normAddr(document.getElementById("trace-address").value.trim());
    var palette = ["#e2b86a", "#9ddecb", "#e08b78", "#b7c7ea", "#d7c4a3", "#e7d38a"];
    function color(id) {
      var hex = normAddr(id).replace(/^0x/, "");
      var n = 0;
      for (var i = 0; i < hex.length; i += 1) n = (n + hex.charCodeAt(i)) % palette.length;
      return palette[n];
    }
    function dim(id) {
      return focus && isAddr(focus) && normAddr(id) !== focus && id !== "other";
    }
    layout.links.forEach(function (link) {
      var x1 = 148;
      var x2 = 470;
      var c = (x2 - x1) / 2;
      var d = "M " + x1 + " " + link.y1 +
        " C " + (x1 + c) + " " + link.y1 + ", " + (x2 - c) + " " + link.y2 + ", " + x2 + " " + link.y2 +
        " L " + x2 + " " + (link.y2 + link.h) +
        " C " + (x2 - c) + " " + (link.y2 + link.h) + ", " + (x1 + c) + " " + (link.y1 + link.h) + ", " + x1 + " " + (link.y1 + link.h) + " Z";
      var path = document.createElementNS("http://www.w3.org/2000/svg", "path");
      path.setAttribute("d", d);
      path.setAttribute("fill", color(link.from));
      path.setAttribute("opacity", dim(link.from) && dim(link.to) ? "0.12" : "0.55");
      var title = document.createElementNS("http://www.w3.org/2000/svg", "title");
      title.textContent = endpointLabel(link.from, "from") + " → " + endpointLabel(link.to, "to") + ": " + formatUnits(link.value, model.decimals);
      path.append(title);
      svg.append(path);
    });
    function drawNodes(nodes, anchor) {
      nodes.forEach(function (item) {
        var rect = document.createElementNS("http://www.w3.org/2000/svg", "rect");
        rect.setAttribute("x", String(item.x));
        rect.setAttribute("y", String(item.y));
        rect.setAttribute("width", "132");
        rect.setAttribute("height", String(item.h));
        rect.setAttribute("rx", "8");
        rect.setAttribute("fill", "#11141a");
        rect.setAttribute("stroke", focus && normAddr(item.id) === focus ? "#e2b86a" : "rgba(244,240,230,0.18)");
        svg.append(rect);
        var text = document.createElementNS("http://www.w3.org/2000/svg", "text");
        text.setAttribute("x", String(item.x + 8));
        text.setAttribute("y", String(item.y + Math.min(item.h, 18) - 2 + 8));
        text.setAttribute("fill", "#f4f0e6");
        text.setAttribute("font-size", "12");
        text.setAttribute("font-family", "ui-monospace, monospace");
        text.textContent = item.id === "other" ? "Other" : endpointLabel(item.id, item.role);
        svg.append(text);
      });
    }
    drawNodes(layout.left, "start");
    drawNodes(layout.right, "end");
    box.append(node("div", { class: "sankey-scroll" }, [svg]));
    var table = node("table", { class: "data" });
    table.append(node("thead", {}, [node("tr", {}, [
      node("th", {}, ["From"]),
      node("th", {}, ["To"]),
      node("th", { class: "num" }, ["Amount"]),
    ])]));
    var body = node("tbody");
    graph.links.forEach(function (link) {
      body.append(node("tr", {}, [
        node("td", {}, [link.from === "other" ? "Other" : addrLink(link.from, "from")]),
        node("td", {}, [link.to === "other" ? "Other" : addrLink(link.to, "to")]),
        node("td", { class: "num" }, [formatUnits(link.value, model.decimals)]),
      ]));
    });
    table.append(body);
    box.append(node("div", { class: "table-wrap" }, [table]));
  }

  function renderFeed(model, only) {
    var box = document.getElementById("feed");
    box.replaceChildren();
    var rows = model.transfers.slice().reverse();
    if (only) rows = rows.filter(function (tx) { return tx.from === only || tx.to === only; });
    if (!rows.length) {
      box.append(notice("", "No transfers in this view", only ? "That address has no indexed transfer." : "No Transfer events were found in the scanned range."));
      return;
    }
    var shown = rows.slice(0, model.feedLimit || 25);
    var table = node("table", { class: "data" });
    table.append(node("thead", {}, [node("tr", {}, [
      node("th", {}, ["When"]),
      node("th", {}, ["From"]),
      node("th", {}, ["To"]),
      node("th", { class: "num" }, ["Amount"]),
      node("th", {}, ["Tx"]),
    ])]));
    var body = node("tbody");
    shown.forEach(function (tx) {
      var txCell = tx.tx
        ? node("a", { href: "https://sepolia.arbiscan.io/tx/" + tx.tx, target: "_blank", rel: "noopener noreferrer" }, [shortAddr(tx.tx)])
        : node("span", {}, ["—"]);
      var when = stamp(tx.time);
      body.append(node("tr", {}, [
        node("td", {}, [tx.time ? node("time", { datetime: new Date(tx.time * 1000).toISOString() }, [when]) : when]),
        node("td", {}, [addrLink(tx.from, "from")]),
        node("td", {}, [addrLink(tx.to, "to")]),
        node("td", { class: "num" }, [formatUnits(tx.value, model.decimals)]),
        node("td", {}, [txCell]),
      ]));
    });
    table.append(body);
    box.append(node("div", { class: "table-wrap" }, [table]));
    if (rows.length > shown.length) {
      var more = node("button", { type: "button", class: "button secondary", id: "feed-more" }, ["Show more"]);
      more.addEventListener("click", function () {
        model.feedLimit = (model.feedLimit || 25) + 25;
        renderFeed(model, only);
      });
      box.append(more);
    }
  }

  function renderTrace(model) {
    var out = document.getElementById("trace-out");
    var raw = document.getElementById("trace-address").value.trim();
    out.replaceChildren();
    if (!raw) return;
    if (!isAddr(raw)) {
      out.append(notice("error", "Address not recognized", "Enter a full public address: 0x followed by 40 hex characters. This does not connect a wallet."));
      return;
    }
    var addr = normAddr(raw);
    var traced = traceWallet(model.transfers, addr);
    var balance = 0n;
    model.holders.forEach(function (row) { if (row.address === addr) balance = row.balance; });
    var summary = node("div", { class: "supply-grid" });
    [
      ["Reconstructed balance", formatUnits(balance, model.decimals)],
      ["Received", formatUnits(traced.incoming, model.decimals)],
      ["Sent", formatUnits(traced.outgoing, model.decimals)],
    ].forEach(function (pair) {
      summary.append(node("div", { class: "stat" }, [node("span", {}, [pair[0]]), node("strong", {}, [pair[1]])]));
    });
    out.append(summary);
    out.append(node("p", { class: "tiny" }, [
      "Pseudonymous testnet address. A match is not an identity, and the balance has no real-world value. ",
    ]));
    out.append(node("p", {}, [addrLink(addr), " ", copyBtn(addr)]));
    if (!traced.rows.length) {
      out.append(notice("", "No indexed flow", "This address does not appear in the transfers that were read."));
    }
    renderGraph(model);
    renderFeed(model, addr);
    var params = new URLSearchParams(location.search);
    params.set("address", addr);
    history.replaceState(null, "", location.pathname + "?" + params.toString());
  }

  async function stampBlocks(url, transfers) {
    var blocks = [];
    var seen = new Set();
    transfers.forEach(function (tx) {
      if (tx.time || seen.has(tx.block)) return;
      seen.add(tx.block);
      blocks.push(tx.block);
    });
    var times = new Map();
    var cursor = 0;
    async function worker() {
      while (cursor < blocks.length) {
        var block = blocks[cursor];
        cursor += 1;
        try {
          var data = await rpcCall(url, "eth_getBlockByNumber", ["0x" + block.toString(16), false]);
          if (data && data.timestamp) times.set(block, Number(BigInt(data.timestamp)));
        } catch (err) {
          times.set(block, null);
        }
      }
    }
    var workers = [];
    for (var i = 0; i < Math.min(4, blocks.length); i += 1) workers.push(worker());
    await Promise.all(workers);
    transfers.forEach(function (tx) {
      if (!tx.time && times.has(tx.block)) tx.time = times.get(tx.block);
    });
  }

  async function load() {
    if (busy) return;
    busy = true;
    var status = document.getElementById("tracker-status");
    status.replaceChildren(notice("", "Reading the testnet", "Checking chain id, total supply, and Transfer events. This is a public read."));
    var rpcs = (root.JANAX402.arbitrumSepoliaRpcs || []).slice();
    var lastError = "No public RPC is configured.";
    var used = "";
    var supply = 0n;
    var decimals = 6;
    var symbol = "x402JANA";
    var transfers = [];
    var source = "";
    var incomplete = false;
    var head = null;
    try {
      for (var i = 0; i < rpcs.length; i += 1) {
        try {
          var chain = Number(BigInt(await rpcCall(rpcs[i], "eth_chainId", [])));
          if (chain !== 421614) throw new Error("Unexpected chain id " + chain);
          var supplyHex = await rpcCall(rpcs[i], "eth_call", [{ to: TOKEN, data: "0x18160ddd" }, "latest"]);
          var decHex = await rpcCall(rpcs[i], "eth_call", [{ to: TOKEN, data: "0x313ce567" }, "latest"]);
          var symHex = await rpcCall(rpcs[i], "eth_call", [{ to: TOKEN, data: "0x95d89b41" }, "latest"]);
          supply = BigInt(supplyHex);
          decimals = Number(BigInt(decHex));
          symbol = decodeAbiString(symHex) || symbol;
          used = rpcs[i];
          break;
        } catch (err) {
          lastError = err.message || "RPC failed";
        }
      }
      if (!used) throw new Error(lastError);
      var key = apiKey();
      if (key) {
        try {
          transfers = await fetchEtherscan(key, TOKEN);
          source = "Etherscan v2 API (key from this browser or config) plus RPC total supply";
        } catch (err) {
          source = "";
          lastError = err.message || "Etherscan failed";
        }
      }
      if (!source) {
        var scanned = await scanLogs(used, TOKEN);
        transfers = scanned.logs;
        incomplete = scanned.incomplete;
        head = scanned.latest;
        await stampBlocks(used, transfers);
        source = "public Arbitrum Sepolia RPC";
        if (key) source += " (Etherscan fallback: " + lastError + ")";
      } else {
        head = Number(BigInt(await rpcCall(used, "eth_blockNumber", [])));
      }
      var applied = applyTransfers(transfers);
      var model = {
        supply: supply,
        decimals: decimals,
        symbol: symbol,
        transfers: transfers,
        holders: applied.holders,
        sum: applied.sum,
        incomplete: incomplete,
        source: source,
        fetchedAt: new Date().toISOString(),
        block: head,
        feedLimit: 25,
      };
      root.__janaModel = model;
      status.replaceChildren();
      renderSupply(model);
      renderHolders(model);
      renderGraph(model);
      renderFeed(model, null);
      if (document.getElementById("trace-address").value.trim()) renderTrace(model);
    } catch (err) {
      status.replaceChildren(notice("error", "Data unavailable", (err.message || "The chain read failed.") + " Nothing was changed on-chain. Try Refresh, another RPC in config.js, or an optional Etherscan key stored only in this browser."));
    } finally {
      busy = false;
    }
  }

  document.getElementById("refresh-tracker").addEventListener("click", load);
  document.getElementById("topn").addEventListener("change", function () {
    if (root.__janaModel) renderGraph(root.__janaModel);
  });
  document.getElementById("trace-form").addEventListener("submit", function (event) {
    event.preventDefault();
    if (root.__janaModel) renderTrace(root.__janaModel);
  });
  document.getElementById("trace-clear").addEventListener("click", function () {
    document.getElementById("trace-address").value = "";
    document.getElementById("trace-out").replaceChildren();
    history.replaceState(null, "", location.pathname);
    if (root.__janaModel) {
      renderGraph(root.__janaModel);
      renderFeed(root.__janaModel, null);
    }
  });
  document.getElementById("key-form").addEventListener("submit", function (event) {
    event.preventDefault();
    var value = document.getElementById("etherscan-key").value.trim();
    var note = document.getElementById("key-note");
    if (!value) {
      try { localStorage.removeItem("janax402.etherscanApiKey"); } catch (err) {}
      note.textContent = "No key stored in this browser. The page will use the public RPC.";
      return;
    }
    if (!/^[A-Za-z0-9]{8,80}$/.test(value)) {
      note.textContent = "That does not look like an API key. It was not saved.";
      return;
    }
    try {
      localStorage.setItem("janax402.etherscanApiKey", value);
      document.getElementById("etherscan-key").value = "";
      note.textContent = "Saved in this browser only. It is sent to api.etherscan.io on the next refresh and is not in the git repo.";
    } catch (err) {
      note.textContent = "This browser refused local storage. The key was not saved.";
    }
  });
  document.getElementById("key-clear").addEventListener("click", function () {
    try { localStorage.removeItem("janax402.etherscanApiKey"); } catch (err) {}
    document.getElementById("key-note").textContent = "Cleared the key from this browser.";
  });

  var initial = new URLSearchParams(location.search).get("address") || "";
  if (initial) document.getElementById("trace-address").value = initial;
  load();
  setInterval(function () {
    if (!document.hidden) load();
  }, 90000);
})(typeof globalThis !== "undefined" ? globalThis : this);
