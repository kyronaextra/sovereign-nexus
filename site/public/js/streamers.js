(function () {
  "use strict";
  var F = globalThis.JanaFeeds;
  var output = document.getElementById("overlay-url");
  var steps = Array.prototype.slice.call(document.querySelectorAll("#flow li"));
  var demoOut = document.getElementById("demo-out");
  var running = false;

  function buildUrl(preview) {
    var url = new URL(location.origin + "/overlay/");
    var pairs = document.getElementById("pairs").value.trim() || "BTC-USD,ETH-USD";
    var markets = document.getElementById("market-slugs").value.trim();
    var theme = document.getElementById("theme").value;
    var limit = document.getElementById("limit").value;
    url.searchParams.set("pairs", pairs);
    if (markets) url.searchParams.set("markets", markets);
    url.searchParams.set("limit", limit);
    url.searchParams.set("theme", theme);
    url.searchParams.set("refresh", "30");
    if (preview) url.searchParams.set("preview", "1");
    return url.toString();
  }

  function refreshUrl() {
    output.value = buildUrl(false);
  }

  ["pairs", "market-slugs", "theme", "limit"].forEach(function (id) {
    document.getElementById(id).addEventListener("input", refreshUrl);
    document.getElementById(id).addEventListener("change", refreshUrl);
  });
  refreshUrl();

  document.getElementById("copy-overlay").addEventListener("click", function () {
    var button = document.getElementById("copy-overlay");
    if (!navigator.clipboard || !navigator.clipboard.writeText) {
      output.focus();
      output.select();
      return;
    }
    navigator.clipboard.writeText(output.value).then(function () {
      button.textContent = "Copied";
      setTimeout(function () { button.textContent = "Copy OBS URL"; }, 1200);
    }, function () {
      output.focus();
      output.select();
    });
  });
  document.getElementById("open-preview").addEventListener("click", function () {
    window.open(buildUrl(true), "_blank", "noopener");
  });

  function setStep(index) {
    steps.forEach(function (step, i) {
      step.classList.toggle("is-done", i < index);
      step.classList.toggle("is-current", i === index);
    });
  }

  function panel(title, rows) {
    var box = document.createElement("div");
    box.className = "card";
    var h = document.createElement("h3");
    h.textContent = title;
    box.append(h);
    var list = document.createElement("dl");
    list.className = "facts";
    rows.forEach(function (row) {
      var dt = document.createElement("dt");
      dt.textContent = row[0];
      var dd = document.createElement("dd");
      dd.textContent = row[1];
      var wrap = document.createElement("div");
      wrap.append(dt, dd);
      list.append(wrap);
    });
    box.append(list);
    return box;
  }

  function sampleTerms(note) {
    return panel("HTTP 402 Payment Required — sample terms", [
      ["What it is", "Access to the JanaX402 streamer overlay. Not a bet and not a deposit."],
      ["Network", "Arbitrum Sepolia (chain 421614), testnet"],
      ["Amount", "Not quoted. This demo does not name a price."],
      ["Settlement", "Off. This page will not ask a wallet to sign."],
      ["Note", note],
    ]);
  }

  function describe402(body) {
    var accepts = body && Array.isArray(body.accepts) ? body.accepts[0] : null;
    if (!accepts) {
      return panel("HTTP 402 from the placeholder endpoint", [
        ["Body", "A JSON 402 response arrived. This page will not pay it or return a signed payload."],
        ["Raw keys", Object.keys(body || {}).slice(0, 8).join(", ") || "none"],
      ]);
    }
    return panel("HTTP 402 from the placeholder endpoint", [
      ["Description", String(accepts.description || "Access terms quoted by the endpoint")],
      ["Network", String(accepts.network || "unspecified")],
      ["Asset field", String(accepts.asset || "unspecified")],
      ["maxAmountRequired", String(accepts.maxAmountRequired || "unspecified") + " (raw units, as quoted)"],
      ["Resource", String(accepts.resource || "unspecified")],
      ["This page", "Shows the quote only. It does not sign, post a payment, or settle."],
    ]);
  }

  async function runDemo() {
    if (running) return;
    running = true;
    demoOut.replaceChildren();
    setStep(0);
    var endpoint = F.safeBase((globalThis.JANAX402 || {}).unlockUrl);
    var hostNote = document.getElementById("endpoint-host");
    hostNote.textContent = endpoint
      ? "Placeholder endpoint host: " + new URL(endpoint).host + ". The demo sends GET only."
      : "No unlock endpoint is configured. The demo uses sample terms stored in this page.";
    await wait(350);
    setStep(1);
    var card;
    if (!endpoint) {
      card = sampleTerms("Local sample. No request left this browser.");
    } else {
      try {
        var res = await fetch(endpoint, {
          method: "GET",
          redirect: "manual",
          headers: { Accept: "application/json, text/plain" },
          signal: AbortSignal.timeout(12000),
        });
        if (res.type === "opaqueredirect" || (res.status >= 300 && res.status < 400)) {
          card = sampleTerms("The endpoint redirected. This demo does not follow redirects and sent no payment.");
        } else if (res.status === 402) {
          var text = await res.text();
          var parsed = null;
          try { parsed = JSON.parse(text); } catch (err) { parsed = null; }
          card = parsed ? describe402(parsed) : sampleTerms("The endpoint returned 402 with a non-JSON body, which is not shown. Nothing was paid.");
        } else {
          card = sampleTerms("The endpoint responded HTTP " + res.status + ", not 402. No payment was sent.");
        }
      } catch (err) {
        card = sampleTerms("The placeholder URL could not be read from the browser (" + (err.message || "request failed") + "). Sample terms are shown instead. Nothing was sent.");
      }
    }
    demoOut.append(card);
    await wait(400);
    setStep(2);
    var sign = document.createElement("p");
    sign.textContent = "A live flow would ask a wallet to sign the 402 terms here. This demo does not look for a wallet and does not sign.";
    demoOut.append(sign);
    await wait(400);
    setStep(3);
    var stop = document.createElement("p");
    stop.textContent = "Stopped. Nothing was signed, broadcast, or settled. Settlement stays off.";
    demoOut.append(stop);
    running = false;
  }

  function wait(ms) { return new Promise(function (resolve) { setTimeout(resolve, ms); }); }

  document.getElementById("run-demo").addEventListener("click", runDemo);
  document.getElementById("endpoint-host").textContent = F.safeBase((globalThis.JANAX402 || {}).unlockUrl)
    ? "Placeholder endpoint host: " + new URL(F.safeBase(globalThis.JANAX402.unlockUrl)).host
    : "No unlock endpoint is configured.";
})();
