// /x402-test — HTTP 402 / x402 v2 signalling test route for the janax402-telegram service.
// TESTNET ONLY (Arbitrum Sepolia, eip155:421614). TEST MODE: no verification, no settlement,
// no keys, no RPC calls, no funds moved. Ported from supabase-x402-test/functions/x402-test.

export const X402_PATH = '/x402-test';
const ASSET = '0x4D9b4ea6B9B2E629617dd3309FA90aaC6368c6Bc'; // x402JANA, 6 decimals, EIP-3009 + EIP-2612
const PAY_TO = '0x725EfEaD9694CD0caD820a8ba9A32567C851242B';
const NETWORK = 'eip155:421614';
const AMOUNT = '1000000'; // 1 x402JANA in atomic units (10^6)

const CORS = {
  'access-control-allow-origin': '*',
  'access-control-allow-methods': 'GET, POST, OPTIONS',
  'access-control-allow-headers': 'authorization, content-type, payment-signature, x-payment',
  'access-control-expose-headers': 'PAYMENT-REQUIRED, PAYMENT-RESPONSE',
  'access-control-max-age': '86400',
};

export function isX402Path(url) {
  const path = String(url ?? '').split('?')[0];
  return path === X402_PATH || path === X402_PATH + '/';
}

function paymentRequired(req) {
  const proto = String(req.headers['x-forwarded-proto'] ?? 'https').split(',')[0].trim() || 'https';
  const host = req.headers['x-forwarded-host'] ?? req.headers.host ?? 'localhost';
  return {
    x402Version: 2,
    error: 'PAYMENT-SIGNATURE header is required',
    resource: {
      url: proto + '://' + host + X402_PATH,
      description: 'x402JANA testnet 402 test resource (TEST MODE: nothing is verified or settled)',
      mimeType: 'application/json',
    },
    accepts: [{
      scheme: 'exact',
      network: NETWORK,
      amount: AMOUNT,
      asset: ASSET,
      payTo: PAY_TO,
      maxTimeoutSeconds: 300,
      extra: { name: 'x402JANA', version: '1' },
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

export function handleX402(req, res) {
  const send = (code, body, extra = {}) => {
    res.writeHead(code, { 'content-type': 'application/json; charset=utf-8', 'cache-control': 'no-store', ...CORS, ...extra });
    res.end(body === null ? undefined : JSON.stringify(body, null, 2));
  };
  if (req.method === 'OPTIONS') return send(204, null);
  if (req.method !== 'GET' && req.method !== 'POST') return send(405, { error: 'method not allowed' }, { allow: 'GET, POST, OPTIONS' });

  const hasSig = typeof req.headers['payment-signature'] === 'string';
  const sig = hasSig ? req.headers['payment-signature'] : req.headers['x-payment'];
  if (typeof sig !== 'string') {
    const pr = paymentRequired(req);
    return send(402, pr, { 'payment-required': Buffer.from(JSON.stringify(pr)).toString('base64') });
  }

  const { payload, decodeError } = decodePayload(sig);
  const payer = payload && typeof payload === 'object' ? payload?.payload?.authorization?.from : null;
  // SettlementResponse shape, deliberately success:false with no transaction.
  const paymentResponse = {
    success: false,
    errorReason: 'test_mode_not_settled',
    errorMessage: 'Test mode: the signature was not verified and nothing was settled on-chain.',
    transaction: '',
    network: NETWORK,
    ...(typeof payer === 'string' ? { payer } : {}),
    testMode: true,
  };
  return send(200, {
    testMode: true,
    verified: false,
    settled: false,
    message: 'TEST MODE: payment payload received but NOT verified and NOT settled. No funds moved.',
    receivedHeader: hasSig ? 'PAYMENT-SIGNATURE' : 'X-PAYMENT',
    payload,
    ...(decodeError ? { decodeError } : {}),
    content: { tip: 'Thanks for testing the x402JANA 402 endpoint on Arbitrum Sepolia.' },
  }, { 'payment-response': Buffer.from(JSON.stringify(paymentResponse)).toString('base64') });
}
