// /x402-test — HTTP 402 / x402 v2 route for the janax402-telegram service.
//
// Three modes, chosen with ?mode= :
//   prototype (default) — TESTNET Arbitrum Sepolia (421614), x402JANA. Signature only.
//                         With PAYMENT-SIGNATURE: 200 test mode, verified:false, settled:false.
//   demo                — TESTNET Arbitrum Sepolia (421614), x402JANA 1000000 (1 token).
//                         The payer's own wallet broadcasts transferWithAuthorization; the payload
//                         carries payload.transaction (tx hash). Verified read-only on the Sepolia RPC.
//   mainnet             — MAINNET Arbitrum One (42161), native USDC 10000 ($0.01).
//                         Same self-submit flow; verified read-only on the Arbitrum One RPC.
//
// Whitelist: exactly these chain/asset pairs. The server holds no keys, never signs, never relays,
// and never sends a transaction. Settlement is claimed only when every on-chain check passes.

export const X402_PATH = '/x402-test';
export const PAY_TO = '0x725EfEaD9694CD0caD820a8ba9A32567C851242B';

// Amounts (atomic units, 6 decimals). Change here only.
export const DEMO_AMOUNT = 1000000n;    // 1 x402JANA on Arbitrum Sepolia
export const MAINNET_AMOUNT = 10000n;   // 0.01 USDC on Arbitrum One

export const MODES = Object.freeze({
  prototype: Object.freeze({
    mode: 'prototype', settles: false, testnet: true,
    network: 'eip155:421614', chainId: 421614, chainIdHex: '0x66eee',
    asset: '0x4D9b4ea6B9B2E629617dd3309FA90aaC6368c6Bc', symbol: 'x402JANA', decimals: 6,
    amount: DEMO_AMOUNT, rpc: 'https://sepolia-rollup.arbitrum.io/rpc',
    extra: { name: 'x402JANA', version: '1' },
  }),
  demo: Object.freeze({
    mode: 'demo', settles: true, testnet: true,
    network: 'eip155:421614', chainId: 421614, chainIdHex: '0x66eee',
    asset: '0x4D9b4ea6B9B2E629617dd3309FA90aaC6368c6Bc', symbol: 'x402JANA', decimals: 6,
    amount: DEMO_AMOUNT, rpc: 'https://sepolia-rollup.arbitrum.io/rpc',
    extra: { name: 'x402JANA', version: '1' },
  }),
  mainnet: Object.freeze({
    mode: 'mainnet', settles: true, testnet: false,
    network: 'eip155:42161', chainId: 42161, chainIdHex: '0xa4b1',
    asset: '0xaf88d065e77c8cC2239327C5EDb3A432268e5831', symbol: 'USDC', decimals: 6,
    amount: MAINNET_AMOUNT, rpc: 'https://arb1.arbitrum.io/rpc',
    extra: { name: 'USD Coin', version: '2' },
  }),
});

// Back-compat exports (prototype/testnet values).
export const ASSET = MODES.prototype.asset;
export const NETWORK = MODES.prototype.network;

const TRANSFER_TOPIC = '0xddf252ad1be2c89b69c2b068fc378daa952ba7f163c4a11628f55a4df523b3ef';
const AUTH_USED_TOPIC = '0x98de503528ee59b575ef0c0a2576a82497bfc029a5685b209e9ec333479b10a5';
const HASH_RE = /^0x[0-9a-fA-F]{64}$/;
const ADDR_RE = /^0x[0-9a-fA-F]{40}$/;

const CORS = {
  'access-control-allow-origin': '*',
  'access-control-allow-methods': 'GET, POST, OPTIONS',
  'access-control-allow-headers': 'authorization, content-type, payment-signature, x-payment',
  'access-control-expose-headers': 'PAYMENT-REQUIRED, PAYMENT-RESPONSE',
  'access-control-max-age': '86400',
};

// In-memory replay guard, keyed by network:txhash. Resets whenever the service restarts or redeploys.
const usedTx = new Set();
export function _resetUsedTx() { usedTx.clear(); }

export function isX402Path(url) {
  const path = String(url ?? '').split('?')[0];
  return path === X402_PATH || path === X402_PATH + '/';
}

export function modeFromUrl(url) {
  const q = String(url ?? '').split('?')[1] ?? '';
  const m = new URLSearchParams(q).get('mode');
  if (m === null || m === '') return MODES.prototype;
  return Object.prototype.hasOwnProperty.call(MODES, m) ? MODES[m] : null;
}

const lc = (x) => (typeof x === 'string' ? x.toLowerCase() : '');
const topicAddr = (t) => (typeof t === 'string' && t.length === 66 ? '0x' + t.slice(26).toLowerCase() : '');

function paymentRequired(req, M) {
  const proto = String(req.headers['x-forwarded-proto'] ?? 'https').split(',')[0].trim() || 'https';
  const host = req.headers['x-forwarded-host'] ?? req.headers.host ?? 'localhost';
  const desc = M.mode === 'prototype'
    ? 'x402JANA testnet 402 test resource (TEST PROTOTYPE: nothing is verified or settled)'
    : M.mode === 'demo'
      ? 'x402JANA testnet 402 resource (REAL DEMO: payer submits transferWithAuthorization on Arbitrum Sepolia)'
      : 'USDC 402 resource (MAINNET Arbitrum One: payer submits transferWithAuthorization; payments are final)';
  return {
    x402Version: 2,
    error: 'PAYMENT-SIGNATURE header is required',
    resource: { url: proto + '://' + host + X402_PATH + '?mode=' + M.mode, description: desc, mimeType: 'application/json' },
    accepts: [{
      scheme: 'exact',
      network: M.network,
      amount: M.amount.toString(),
      asset: M.asset,
      payTo: PAY_TO,
      maxTimeoutSeconds: 300,
      extra: { ...M.extra },
    }],
  };
}

function decodePayload(sig) {
  try {
    const t = String(sig).trim().replace(/-/g, '+').replace(/_/g, '/');
    if (!/^[A-Za-z0-9+/]*={0,2}$/.test(t)) throw new Error('invalid base64 characters');
    return { payload: JSON.parse(Buffer.from(t, 'base64').toString('utf8')), decodeError: null };
  } catch (e) {
    return { payload: null, decodeError: 'PAYMENT-SIGNATURE was not valid base64 JSON: ' + (e?.message ?? String(e)) };
  }
}

async function rpc(M, method, params, rpcUrl, fetchImpl) {
  const res = await fetchImpl(rpcUrl ?? M.rpc, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ jsonrpc: '2.0', id: 1, method, params }),
    signal: AbortSignal.timeout(15000),
  });
  if (!res.ok) throw new Error('rpc http ' + res.status);
  const j = await res.json();
  if (j.error) throw new Error('rpc error');
  return j.result;
}

const fail = (reason, message) => ({ ok: false, reason, message });

// Structural checks for settling modes (no network).
export function checkPayloadShape(p, M) {
  if (!M || !M.settles) return fail('invalid_mode', 'This mode does not settle.');
  if (!p || typeof p !== 'object') return fail('invalid_payload', 'Payment payload is not a JSON object.');
  if (p.x402Version !== 2) return fail('invalid_x402_version', 'x402Version must be 2.');
  const a = p.accepted;
  if (!a || typeof a !== 'object') return fail('invalid_payload', 'Missing accepted requirements.');
  if (a.network !== M.network) return fail('invalid_network', 'accepted.network must be ' + M.network + ' for mode ' + M.mode + '.');
  if (a.scheme !== 'exact') return fail('unsupported_scheme', 'Only the exact scheme is accepted.');
  if (lc(a.asset) !== lc(M.asset)) return fail('invalid_asset', 'accepted.asset must be the ' + M.symbol + ' contract for ' + M.network + '.');
  if (lc(a.payTo) !== lc(PAY_TO)) return fail('invalid_pay_to', 'payTo does not match this resource.');
  let amt;
  try { amt = BigInt(a.amount); } catch { return fail('invalid_amount', 'amount is not an integer.'); }
  if (amt !== M.amount) return fail('invalid_amount', 'amount must be exactly ' + M.amount.toString() + ' for mode ' + M.mode + '.');
  const inner = p.payload;
  if (!inner || typeof inner !== 'object') return fail('invalid_payload', 'Missing payload.');
  const auth = inner.authorization;
  if (!auth || typeof auth !== 'object') return fail('invalid_payload', 'Missing payload.authorization.');
  if (!ADDR_RE.test(String(auth.from))) return fail('invalid_payload', 'authorization.from is not an address.');
  if (lc(auth.to) !== lc(PAY_TO)) return fail('invalid_pay_to', 'authorization.to is not the payTo address.');
  let val;
  try { val = BigInt(auth.value); } catch { return fail('invalid_amount', 'authorization.value is not an integer.'); }
  if (val !== M.amount) return fail('invalid_amount', 'authorization.value must be exactly ' + M.amount.toString() + '.');
  if (!HASH_RE.test(String(auth.nonce))) return fail('invalid_payload', 'authorization.nonce is not bytes32.');
  if (inner.transaction === undefined || inner.transaction === null || inner.transaction === '')
    return fail('transaction_required', 'Mode ' + M.mode + ' needs payload.transaction (the hash of the transferWithAuthorization tx your wallet sent).');
  if (!HASH_RE.test(String(inner.transaction))) return fail('invalid_transaction_hash', 'payload.transaction is not a 32-byte tx hash.');
  return { ok: true };
}

// Read-only on-chain verification of a client-broadcast transferWithAuthorization.
export async function verifySettlement(p, M, { rpcUrl, fetchImpl = fetch } = {}) {
  const shape = checkPayloadShape(p, M);
  if (!shape.ok) return shape;
  const auth = p.payload.authorization;
  const txHash = lc(p.payload.transaction);
  const key = M.network + ':' + txHash;
  if (usedTx.has(key)) return fail('transaction_already_used', 'This transaction hash was already used for a payment.');

  let chainIdHex, tx, receipt;
  try {
    chainIdHex = await rpc(M, 'eth_chainId', [], rpcUrl, fetchImpl);
    if (BigInt(chainIdHex) !== BigInt(M.chainId)) return fail('wrong_chain', 'RPC chain id is not ' + M.chainId + '.');
    [tx, receipt] = await Promise.all([
      rpc(M, 'eth_getTransactionByHash', [txHash], rpcUrl, fetchImpl),
      rpc(M, 'eth_getTransactionReceipt', [txHash], rpcUrl, fetchImpl),
    ]);
  } catch (e) {
    return fail('rpc_unavailable', 'Could not read ' + M.network + ': ' + (e?.message ?? String(e)));
  }
  if (!receipt || !tx) return fail('transaction_not_found', 'No mined transaction with this hash on ' + M.network + '.');
  if (tx.chainId !== undefined && tx.chainId !== null && BigInt(tx.chainId) !== BigInt(M.chainId))
    return fail('wrong_chain', 'Transaction is not on chain ' + M.chainId + '.');
  if (receipt.status !== '0x1') return fail('transaction_failed', 'Transaction receipt status is not success.');
  if (lc(tx.to) !== lc(M.asset) || (receipt.to && lc(receipt.to) !== lc(M.asset)))
    return fail('wrong_recipient_contract', 'Transaction was not sent to the ' + M.symbol + ' contract.');

  const logs = Array.isArray(receipt.logs) ? receipt.logs : [];
  const from = lc(auth.from);
  const transfer = logs.find((l) => lc(l.address) === lc(M.asset) && Array.isArray(l.topics) && l.topics.length === 3 &&
    lc(l.topics[0]) === TRANSFER_TOPIC && topicAddr(l.topics[1]) === from && topicAddr(l.topics[2]) === lc(PAY_TO) &&
    (() => { try { return BigInt(l.data) >= M.amount; } catch { return false; } })());
  if (!transfer) return fail('transfer_not_found', 'No ' + M.symbol + ' Transfer of at least ' + M.amount.toString() + ' from authorization.from to payTo in this transaction.');

  const nonce = lc(auth.nonce);
  const authUsed = logs.find((l) => lc(l.address) === lc(M.asset) && Array.isArray(l.topics) && l.topics.length === 3 &&
    lc(l.topics[0]) === AUTH_USED_TOPIC && topicAddr(l.topics[1]) === from && lc(l.topics[2]) === nonce);
  if (!authUsed) return fail('authorization_event_missing', 'No AuthorizationUsed event for authorization.from and the signed nonce (not a transferWithAuthorization payment).');

  usedTx.add(key);
  let value = 0n; try { value = BigInt(transfer.data); } catch {}
  return { ok: true, txHash, payer: auth.from, amount: value.toString(), blockNumber: receipt.blockNumber };
}

export async function handleX402(req, res, opts = {}) {
  const send = (code, body, extra = {}) => {
    res.writeHead(code, { 'content-type': 'application/json; charset=utf-8', 'cache-control': 'no-store', ...CORS, ...extra });
    res.end(body === null ? undefined : JSON.stringify(body, null, 2));
  };
  const b64 = (o) => Buffer.from(JSON.stringify(o)).toString('base64');
  if (req.method === 'OPTIONS') return send(204, null);
  if (req.method !== 'GET' && req.method !== 'POST') return send(405, { error: 'method not allowed' }, { allow: 'GET, POST, OPTIONS' });

  const M = modeFromUrl(req.url);
  if (!M) return send(400, { error: 'unknown mode', allowed: Object.keys(MODES) });

  const hasSig = typeof req.headers['payment-signature'] === 'string';
  const sig = hasSig ? req.headers['payment-signature'] : req.headers['x-payment'];
  if (typeof sig !== 'string') {
    const pr = paymentRequired(req, M);
    return send(402, pr, { 'payment-required': b64(pr) });
  }

  const { payload, decodeError } = decodePayload(sig);
  const payer = payload && typeof payload === 'object' ? payload?.payload?.authorization?.from : null;
  const receivedHeader = hasSig ? 'PAYMENT-SIGNATURE' : 'X-PAYMENT';
  const txField = payload && typeof payload === 'object' ? payload?.payload?.transaction : undefined;
  const hasTx = !(txField === undefined || txField === null || txField === '');

  // Prototype mode, or a settling mode without a tx hash: unchanged test-mode reply, never settled.
  if (M.mode === 'prototype' || !hasTx) {
    const paymentResponse = {
      success: false,
      errorReason: 'test_mode_not_settled',
      errorMessage: M.mode === 'prototype'
        ? 'Test prototype: the signature was not verified and nothing was settled on-chain.'
        : 'Test mode: no payload.transaction was supplied, so nothing was verified or settled on-chain.',
      transaction: '',
      network: MODES.prototype.network,
      ...(typeof payer === 'string' ? { payer } : {}),
      testMode: true,
    };
    return send(200, {
      mode: M.mode,
      testMode: true,
      verified: false,
      settled: false,
      message: 'TEST MODE: payment payload received but NOT verified and NOT settled. No funds moved.',
      receivedHeader,
      payload,
      ...(decodeError ? { decodeError } : {}),
      content: { tip: 'Thanks for testing the x402JANA 402 endpoint.' },
    }, { 'payment-response': b64(paymentResponse) });
  }

  const v = await verifySettlement(payload, M, opts);
  if (!v.ok) {
    const pr = paymentRequired(req, M);
    pr.error = 'Payment not verified: ' + v.reason;
    const paymentResponse = {
      success: false,
      errorReason: v.reason,
      errorMessage: v.message,
      transaction: typeof txField === 'string' && HASH_RE.test(txField) ? lc(txField) : '',
      network: M.network,
      ...(typeof payer === 'string' ? { payer } : {}),
      testMode: false,
    };
    return send(402, {
      mode: M.mode,
      testMode: false,
      verified: false,
      settled: false,
      errorReason: v.reason,
      message: v.message + ' Settlement is NOT claimed.',
      receivedHeader,
      paymentRequired: pr,
    }, { 'payment-response': b64(paymentResponse), 'payment-required': b64(pr) });
  }

  const paymentResponse = {
    success: true,
    transaction: v.txHash,
    network: M.network,
    payer: v.payer,
    amount: v.amount,
  };
  return send(200, {
    mode: M.mode,
    testMode: false,
    verified: true,
    settled: true,
    txHash: v.txHash,
    network: M.network,
    asset: M.asset,
    payer: v.payer,
    amount: v.amount,
    blockNumber: v.blockNumber,
    explorer: (M.testnet ? 'https://sepolia.arbiscan.io/tx/' : 'https://arbiscan.io/tx/') + v.txHash,
    message: 'Verified on ' + M.network + ': ' + M.symbol + ' transferWithAuthorization to payTo confirmed on-chain.',
    receivedHeader,
  }, { 'payment-response': b64(paymentResponse) });
}
