// x402 payload builder shared by the /x402-test/ page (browser) and the headless tests (node).
// Pure functions only: no network, no wallet, no transactions.
(function (root) {
  "use strict";

  const ENDPOINT = "https://janax402-telegram.onrender.com/x402-test";
  const PAY_TO = "0x725EfEaD9694CD0caD820a8ba9A32567C851242B";
  const DECIMALS = 6;

  // Hard-coded whitelist: exactly these three modes and their chain/asset/amount.
  const MODES = {
    prototype: {
      mode: "prototype", label: "Test prototype", settles: false,
      network: "eip155:421614", chainId: 421614, chainIdHex: "0x66eee", chainName: "Arbitrum Sepolia",
      asset: "0x4D9b4ea6B9B2E629617dd3309FA90aaC6368c6Bc", symbol: "x402JANA", amount: "1000000",
      domainName: "x402JANA", domainVersion: "1",
      rpc: "https://sepolia-rollup.arbitrum.io/rpc", explorer: "https://sepolia.arbiscan.io",
    },
    demo: {
      mode: "demo", label: "Real demo", settles: true,
      network: "eip155:421614", chainId: 421614, chainIdHex: "0x66eee", chainName: "Arbitrum Sepolia",
      asset: "0x4D9b4ea6B9B2E629617dd3309FA90aaC6368c6Bc", symbol: "x402JANA", amount: "1000000",
      domainName: "x402JANA", domainVersion: "1",
      rpc: "https://sepolia-rollup.arbitrum.io/rpc", explorer: "https://sepolia.arbiscan.io",
    },
    mainnet: {
      mode: "mainnet", label: "Mainnet", settles: true,
      network: "eip155:42161", chainId: 42161, chainIdHex: "0xa4b1", chainName: "Arbitrum One",
      asset: "0xaf88d065e77c8cC2239327C5EDb3A432268e5831", symbol: "USDC", amount: "10000",
      domainName: "USD Coin", domainVersion: "2",
      rpc: "https://arb1.arbitrum.io/rpc", explorer: "https://arbiscan.io",
    },
  };
  // Back-compat names (test prototype values).
  const TOKEN = MODES.prototype.asset;
  const NETWORK = MODES.prototype.network;
  const CHAIN_ID = MODES.prototype.chainId;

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

  function getMode(name) {
    if (!Object.prototype.hasOwnProperty.call(MODES, name)) throw new Error("Unknown mode: " + name);
    return MODES[name];
  }

  // Every requirement field must equal the hard-coded values for this mode, or we refuse.
  function assertRequirement(req, M) {
    const bad = [];
    if (!req || typeof req !== "object") throw new Error("Missing payment requirement; refusing");
    if (req.scheme !== "exact") bad.push("scheme");
    if (req.network !== M.network) bad.push("network " + req.network + " != " + M.network);
    if (!eqAddr(req.asset, M.asset)) bad.push("asset");
    if (!eqAddr(req.payTo, PAY_TO)) bad.push("payTo");
    if (String(req.amount) !== M.amount) bad.push("amount " + req.amount + " != " + M.amount);
    const ex = req.extra || {};
    if (ex.name !== M.domainName) bad.push("extra.name");
    if (String(ex.version) !== M.domainVersion) bad.push("extra.version");
    if (bad.length) throw new Error("Requirements do not match the hard-coded " + M.label + " values (" + bad.join(", ") + "); refusing to sign");
    return req;
  }

  // mode is optional for back-compat: without it, behaves as the original testnet prototype check.
  function pickRequirement(pr, mode) {
    if (!pr || pr.x402Version !== 2 || !Array.isArray(pr.accepts)) throw new Error("Not an x402 v2 PaymentRequired object");
    if (mode === undefined) {
      const req = pr.accepts.find((a) => a && a.scheme === "exact" && a.network === NETWORK && eqAddr(a.asset, TOKEN));
      if (!req) throw new Error("No exact-scheme x402JANA option on Arbitrum Sepolia was offered");
      if (!eqAddr(req.payTo, PAY_TO)) throw new Error("payTo differs from the expected JANA wallet; refusing to sign");
      if (!/^[0-9]+$/.test(String(req.amount))) throw new Error("amount is not an atomic integer string");
      return req;
    }
    const M = getMode(mode);
    if (pr.accepts.length !== 1) throw new Error("Expected exactly one payment option; refusing");
    return assertRequirement(pr.accepts[0], M);
  }

  function randomNonce(cryptoObj) {
    const c = cryptoObj || root.crypto;
    const b = new Uint8Array(32);
    c.getRandomValues(b);
    return "0x" + Array.from(b, (x) => x.toString(16).padStart(2, "0")).join("");
  }

  // Build the EIP-712 typed data for EIP-3009 transferWithAuthorization.
  function buildTypedData(req, from, nowSec, nonce, mode) {
    const M = getMode(mode === undefined ? "prototype" : mode);
    if (mode !== undefined) assertRequirement(req, M);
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
          name: M.domainName,
          version: M.domainVersion,
          chainId: M.chainId,
          verifyingContract: M.asset,
        },
        message: message,
      },
    };
  }

  // x402 v2 PaymentPayload for the exact EVM scheme. txHash (optional) goes in payload.transaction.
  function buildPaymentPayload(pr, req, authorization, signature, txHash) {
    const inner = { signature: signature, authorization: authorization };
    if (txHash) inner.transaction = txHash;
    return { x402Version: 2, resource: pr.resource, accepted: req, payload: inner };
  }

  const pad32 = (hex) => hex.toLowerCase().replace(/^0x/, "").padStart(64, "0");

  // Calldata for transferWithAuthorization(address,address,uint256,uint256,uint256,bytes32,uint8,bytes32,bytes32)
  // selector 0xe3ee160e. The caller (user's wallet) sends it; this only encodes.
  function encodeTransferWithAuthorization(a, signature) {
    const sig = String(signature).replace(/^0x/, "");
    if (!/^[0-9a-fA-F]{130}$/.test(sig)) throw new Error("Expected a 65-byte signature");
    let v = parseInt(sig.slice(128, 130), 16);
    if (v < 27) v += 27;
    if (v !== 27 && v !== 28) throw new Error("Unexpected signature v");
    return "0xe3ee160e" +
      pad32(a.from) + pad32(a.to) + pad32(BigInt(a.value).toString(16)) +
      pad32(BigInt(a.validAfter).toString(16)) + pad32(BigInt(a.validBefore).toString(16)) +
      pad32(a.nonce) + pad32(v.toString(16)) + sig.slice(0, 64) + sig.slice(64, 128);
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

  function encodeHeader(obj) { return utf8ToBase64(JSON.stringify(obj)); }
  function decodeHeader(b64) { return JSON.parse(base64ToUtf8(b64)); }

  function formatAmount(atomic, decimals) {
    const d = decimals == null ? DECIMALS : decimals;
    const s = String(atomic).padStart(d + 1, "0");
    const whole = s.slice(0, s.length - d);
    const frac = s.slice(s.length - d).replace(/0+$/, "");
    return frac ? whole + "." + frac : whole;
  }

  root.X402Core = {
    ENDPOINT, TOKEN, PAY_TO, NETWORK, CHAIN_ID, DECIMALS, TYPES, MODES,
    getMode, assertRequirement, pickRequirement, randomNonce, buildTypedData, buildPaymentPayload,
    encodeTransferWithAuthorization, encodeHeader, decodeHeader, formatAmount,
  };
})(typeof globalThis !== "undefined" ? globalThis : this);
