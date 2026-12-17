// x402 payload builder shared by the /x402-test/ page (browser) and the headless test (node).
// Pure functions only: no network, no wallet, no transactions.
(function (root) {
  "use strict";

  const ENDPOINT = "https://janax402-telegram.onrender.com/x402-test";
  const TOKEN = "0x4D9b4ea6B9B2E629617dd3309FA90aaC6368c6Bc";
  const PAY_TO = "0x725EfEaD9694CD0caD820a8ba9A32567C851242B";
  const NETWORK = "eip155:421614";
  const CHAIN_ID = 421614;
  const DECIMALS = 6;

  const TYPES = {
    TransferWithAuthorization: [
      { name: "from", type: "address" },
      { name: "to", type: "address" },
      { name: "value", type: "uint256" },
      { name: "validAfter", type: "uint256" },
      { name: "validBefore", type: "uint256" },
      { name: "nonce", type: "bytes32" },
    ],
  };

  function eqAddr(a, b) {
    return typeof a === "string" && typeof b === "string" && a.toLowerCase() === b.toLowerCase();
  }

  // Pick the exact / Arbitrum Sepolia / x402JANA option and refuse anything unexpected.
  function pickRequirement(pr) {
    if (!pr || pr.x402Version !== 2 || !Array.isArray(pr.accepts)) throw new Error("Not an x402 v2 PaymentRequired object");
    const req = pr.accepts.find((a) => a && a.scheme === "exact" && a.network === NETWORK && eqAddr(a.asset, TOKEN));
    if (!req) throw new Error("No exact-scheme x402JANA option on Arbitrum Sepolia was offered");
    if (!eqAddr(req.payTo, PAY_TO)) throw new Error("payTo differs from the expected JANA wallet; refusing to sign");
    if (!/^[0-9]+$/.test(String(req.amount))) throw new Error("amount is not an atomic integer string");
    return req;
  }

  function randomNonce(cryptoObj) {
    const c = cryptoObj || root.crypto;
    const b = new Uint8Array(32);
    c.getRandomValues(b);
    return "0x" + Array.from(b, (x) => x.toString(16).padStart(2, "0")).join("");
  }

  // Build the EIP-712 typed data for EIP-3009 transferWithAuthorization.
  function buildTypedData(req, from, nowSec, nonce) {
    const timeout = Math.min(Number(req.maxTimeoutSeconds || 300), 300);
    const message = {
      from: from,
      to: req.payTo,
      value: String(req.amount),
      validAfter: "0",
      validBefore: String(Math.floor(nowSec) + timeout),
      nonce: nonce,
    };
    return {
      authorization: message,
      typedData: {
        types: {
          EIP712Domain: [
            { name: "name", type: "string" },
            { name: "version", type: "string" },
            { name: "chainId", type: "uint256" },
            { name: "verifyingContract", type: "address" },
          ],
          ...TYPES,
        },
        primaryType: "TransferWithAuthorization",
        domain: {
          name: (req.extra && req.extra.name) || "x402JANA",
          version: (req.extra && req.extra.version) || "1",
          chainId: CHAIN_ID,
          verifyingContract: req.asset,
        },
        message: message,
      },
    };
  }

  // x402 v2 PaymentPayload for the exact EVM scheme.
  function buildPaymentPayload(pr, req, authorization, signature) {
    return {
      x402Version: 2,
      resource: pr.resource,
      accepted: req,
      payload: { signature: signature, authorization: authorization },
    };
  }

  function utf8ToBase64(str) {
    const bytes = new TextEncoder().encode(str);
    let bin = "";
    for (const b of bytes) bin += String.fromCharCode(b);
    return btoa(bin);
  }

  function base64ToUtf8(b64) {
    const t = String(b64).trim().replace(/-/g, "+").replace(/_/g, "/");
    const bin = atob(t + "=".repeat((4 - (t.length % 4)) % 4));
    return new TextDecoder().decode(Uint8Array.from(bin, (c) => c.charCodeAt(0)));
  }

  function encodeHeader(obj) {
    return utf8ToBase64(JSON.stringify(obj));
  }

  function decodeHeader(b64) {
    return JSON.parse(base64ToUtf8(b64));
  }

  function formatAmount(atomic, decimals) {
    const d = decimals == null ? DECIMALS : decimals;
    const s = String(atomic).padStart(d + 1, "0");
    const whole = s.slice(0, s.length - d);
    const frac = s.slice(s.length - d).replace(/0+$/, "");
    return frac ? whole + "." + frac : whole;
  }

  root.X402Core = {
    ENDPOINT, TOKEN, PAY_TO, NETWORK, CHAIN_ID, DECIMALS, TYPES,
    pickRequirement, randomNonce, buildTypedData, buildPaymentPayload,
    encodeHeader, decodeHeader, formatAmount,
  };
})(typeof globalThis !== "undefined" ? globalThis : this);
