import assert from 'node:assert/strict';
import { once } from 'node:events';
import test from 'node:test';
import { makeServer } from './jana-webhook.mjs';

const secret = 'synthetic-test-value-01234567890123456';
const fixture = {
  update_id: 1, message: {chat: {id: 123, type: 'private'}, from: {id: 123, is_bot: false}, text: '/start test'}
};

async function fixtureServer(t, key) {
  const server = makeServer({secret: key}).listen(0, '127.0.0.1');
  t.after(() => new Promise(resolve => server.close(resolve)));
  await once(server, 'listening');
  const url = `http://127.0.0.1:${server.address().port}`;
  return {
    health: () => fetch(url + '/healthz'),
    post: (update, token) => fetch(url + '/telegram/webhook', {
      method: 'POST', headers: {'content-type': 'application/json',
         ...(token ? {'x-telegram-bot-api-secret-token': token} : {})},
      body: JSON.stringify(update),
    }),
  };
}

test('public health works but webhook is disabled without a secret', async t => {
  const api = await fixtureServer(t, '');
  const health = await (await api.health()).json();
  assert.deepEqual(health, {service: 'janax402-telegram', webhook_configured: false, payments: 'not_connected'});
  assert.equal((await api.post(fixture, secret)).status, 403);
});

test('rejects missing or wrong secret; returns an official-site button for /start', async t => {
  const api = await fixtureServer(t, secret);
  assert.equal((await api.post(fixture)).status, 403);
  assert.equal((await api.post(fixture, secret.replace('synthetic', 'different'))).status, 403);
  const r = await (await api.post(fixture, secret)).json();
  assert.equal(r.method, 'sendMessage');
  assert.equal(r.chat_id, 123);
  assert.equal(r.reply_markup.inline_keyboard[0][0].url, 'https://janax402.onrender.com/');
});

test('Mini App opens, group updates are ignored, and send data cannot initiate payment', async t => {
  const api = await fixtureServer(t, secret);
  const cmd = structuredClone(fixture);
  cmd.message.text = '/app';
  const r = await (await api.post(cmd, secret)).json();
  const url = r.reply_markup.keyboard[0][0].web_app.url;
  assert.equal(new URL(url).origin, 'https://kyronaextra.github.io');
  assert.ok(new URL(url).hash.startsWith('#d='));
  cmd.message.chat.type = 'group';
  assert.deepEqual(await (await api.post(cmd, secret)).json(), {ok: true});
  cmd.message.chat.type = 'private';
  cmd.message.text = undefined;
  cmd.message.web_app_data = {data: '{"a":"send","amount":"1"}'};
  const reply = await (await api.post(cmd, secret)).json();
  assert.match(reply.text, /No payment was made/);
});
// ---- /x402-test (HTTP 402 / x402 v2 test route, test mode) ----
async function x402Server(t) {
  const server = makeServer({secret}).listen(0, '127.0.0.1');
  t.after(() => new Promise(resolve => server.close(resolve)));
  await once(server, 'listening');
  return 'http://127.0.0.1:' + server.address().port;
}

test('/x402-test without payment header returns 402 + decodable x402 v2 PAYMENT-REQUIRED', async t => {
  const base = await x402Server(t);
  const res = await fetch(base + '/x402-test');
  assert.equal(res.status, 402);
  assert.equal(res.headers.get('access-control-allow-origin'), '*');
  const pr = JSON.parse(Buffer.from(res.headers.get('payment-required'), 'base64').toString('utf8'));
  assert.deepEqual(pr, await res.json());
  assert.equal(pr.x402Version, 2);
  assert.equal(pr.accepts.length, 1);
  const a = pr.accepts[0];
  assert.equal(a.scheme, 'exact');
  assert.equal(a.network, 'eip155:421614');
  assert.equal(a.amount, '1000000');
  assert.equal(a.asset, '0x4D9b4ea6B9B2E629617dd3309FA90aaC6368c6Bc');
  assert.equal(a.payTo, '0x725EfEaD9694CD0caD820a8ba9A32567C851242B');
  assert.equal(a.maxTimeoutSeconds, 300);
  assert.deepEqual(a.extra, {name: 'x402JANA', version: '1'});
  assert.ok(pr.resource.url.endsWith('/x402-test?mode=prototype'));
  assert.equal(pr.resource.mimeType, 'application/json');
});

test('/x402-test with PAYMENT-SIGNATURE or X-PAYMENT returns 200 test mode, not verified, not settled', async t => {
  const base = await x402Server(t);
  const payload = {x402Version: 2, payload: {authorization: {from: '0x0000000000000000000000000000000000000001'}}};
  const sig = Buffer.from(JSON.stringify(payload)).toString('base64');
  for (const h of ['payment-signature', 'x-payment']) {
    const res = await fetch(base + '/x402-test', {method: 'POST', headers: {[h]: sig}});
    assert.equal(res.status, 200);
    const body = await res.json();
    assert.equal(body.testMode, true);
    assert.equal(body.verified, false);
    assert.equal(body.settled, false);
    assert.deepEqual(body.payload, payload);
    const pr = JSON.parse(Buffer.from(res.headers.get('payment-response'), 'base64').toString('utf8'));
    assert.equal(pr.success, false);
    assert.equal(pr.transaction, '');
    assert.equal(pr.testMode, true);
    assert.equal(pr.payer, '0x0000000000000000000000000000000000000001');
  }
  const bad = await fetch(base + '/x402-test', {headers: {'payment-signature': '!!!'}});
  assert.equal(bad.status, 200);
  const badBody = await bad.json();
  assert.equal(badBody.payload, null);
  assert.match(badBody.decodeError, /not valid base64 JSON/);
});

test('/x402-test handles OPTIONS preflight and rejects other methods; existing routes unchanged', async t => {
  const base = await x402Server(t);
  const opt = await fetch(base + '/x402-test', {method: 'OPTIONS'});
  assert.equal(opt.status, 204);
  assert.match(opt.headers.get('access-control-allow-headers'), /payment-signature/);
  assert.equal((await fetch(base + '/x402-test', {method: 'DELETE'})).status, 405);
  assert.equal((await fetch(base + '/healthz')).status, 200);
  assert.equal((await fetch(base + '/')).status, 200);
  assert.equal((await fetch(base + '/nope')).status, 404);
  assert.equal((await fetch(base + '/telegram/webhook', {method: 'POST'})).status, 403);
});
// ---- modes + on-chain verification (mocked RPC) ----
import { verifySettlement, MODES, _resetUsedTx } from './x402-test.mjs';

const PAYTO = '0x725EfEaD9694CD0caD820a8ba9A32567C851242B';
const FROM = '0x1111111111111111111111111111111111111111';
const NONCE = '0x' + 'ab'.repeat(32);
const TX = '0x' + 'cd'.repeat(32);
const T_TRANSFER = '0xddf252ad1be2c89b69c2b068fc378daa952ba7f163c4a11628f55a4df523b3ef';
const T_AUTH = '0x98de503528ee59b575ef0c0a2576a82497bfc029a5685b209e9ec333479b10a5';
const topic = (a) => '0x' + '0'.repeat(24) + a.slice(2).toLowerCase();
const word = (n) => '0x' + BigInt(n).toString(16).padStart(64, '0');

function payloadFor(M, over = {}) {
  const p = {
    x402Version: 2,
    accepted: {scheme: 'exact', network: M.network, amount: M.amount.toString(), asset: M.asset, payTo: PAYTO, maxTimeoutSeconds: 300, extra: {...M.extra}},
    payload: {signature: '0x' + '11'.repeat(65), authorization: {from: FROM, to: PAYTO, value: M.amount.toString(), validAfter: '0', validBefore: '9999999999', nonce: NONCE}, transaction: TX},
  };
  return {...p, ...over};
}
function chainFor(M, o = {}) {
  const asset = o.logAsset ?? M.asset;
  const logs = [];
  if (!o.noTransfer) logs.push({address: asset, topics: [T_TRANSFER, topic(o.from ?? FROM), topic(o.to ?? PAYTO)], data: word(o.value ?? M.amount)});
  if (!o.noAuth) logs.push({address: asset, topics: [T_AUTH, topic(o.authFrom ?? FROM), o.nonce ?? NONCE], data: '0x'});
  return {
    chainId: o.rpcChainId ?? M.chainIdHex,
    tx: o.notFound ? null : {to: o.txTo ?? M.asset, chainId: o.txChainId ?? M.chainIdHex},
    receipt: o.notFound ? null : {status: o.status ?? '0x1', to: o.txTo ?? M.asset, logs, blockNumber: '0x10'},
  };
}
function mockFetch(chain) {
  return async (_url, init) => {
    const {method} = JSON.parse(init.body);
    const result = method === 'eth_chainId' ? chain.chainId : method === 'eth_getTransactionByHash' ? chain.tx : method === 'eth_getTransactionReceipt' ? chain.receipt : null;
    return {ok: true, json: async () => ({jsonrpc: '2.0', id: 1, result})};
  };
}
const hdr = (p) => Buffer.from(JSON.stringify(p)).toString('base64');

test('402 advertises the matching requirements for each mode; unknown mode is 400', async t => {
  const base = await x402Server(t);
  const want = {
    prototype: ['eip155:421614', '1000000', '0x4D9b4ea6B9B2E629617dd3309FA90aaC6368c6Bc'],
    demo: ['eip155:421614', '1000000', '0x4D9b4ea6B9B2E629617dd3309FA90aaC6368c6Bc'],
    mainnet: ['eip155:42161', '10000', '0xaf88d065e77c8cC2239327C5EDb3A432268e5831'],
  };
  for (const [mode, [net, amt, asset]] of Object.entries(want)) {
    const res = await fetch(base + '/x402-test?mode=' + mode);
    assert.equal(res.status, 402);
    const pr = JSON.parse(Buffer.from(res.headers.get('payment-required'), 'base64').toString('utf8'));
    assert.equal(pr.accepts[0].network, net);
    assert.equal(pr.accepts[0].amount, amt);
    assert.equal(pr.accepts[0].asset, asset);
    assert.equal(pr.accepts[0].payTo, PAYTO);
    assert.ok(pr.resource.url.endsWith('?mode=' + mode));
  }
  const m = JSON.parse(Buffer.from((await fetch(base + '/x402-test?mode=mainnet')).headers.get('payment-required'), 'base64').toString('utf8'));
  assert.deepEqual(m.accepts[0].extra, {name: 'USD Coin', version: '2'});
  assert.equal((await fetch(base + '/x402-test?mode=bogus')).status, 400);
});

test('prototype ignores a tx hash and stays test mode; demo without tx hash stays test mode', async t => {
  const base = await x402Server(t);
  const r1 = await fetch(base + '/x402-test?mode=prototype', {headers: {'payment-signature': hdr(payloadFor(MODES.demo))}});
  const b1 = await r1.json();
  assert.equal(r1.status, 200); assert.equal(b1.testMode, true); assert.equal(b1.verified, false); assert.equal(b1.settled, false);
  const p = payloadFor(MODES.demo); delete p.payload.transaction;
  const r2 = await fetch(base + '/x402-test?mode=demo', {headers: {'payment-signature': hdr(p)}});
  const b2 = await r2.json();
  assert.equal(r2.status, 200); assert.equal(b2.settled, false);
});

for (const mode of ['demo', 'mainnet']) {
  const M = MODES[mode];
  test(mode + ': verifySettlement passes only when every on-chain check holds', async () => {
    _resetUsedTx();
    const ok = await verifySettlement(payloadFor(M), M, {fetchImpl: mockFetch(chainFor(M))});
    assert.equal(ok.ok, true, JSON.stringify(ok));
    const replay = await verifySettlement(payloadFor(M), M, {fetchImpl: mockFetch(chainFor(M))});
    assert.equal(replay.reason, 'transaction_already_used');
  });

  const cases = [
    ['not found', {}, {notFound: true}, 'transaction_not_found'],
    ['reverted', {}, {status: '0x0'}, 'transaction_failed'],
    ['rpc on wrong chain', {}, {rpcChainId: '0x1'}, 'wrong_chain'],
    ['tx chainId mismatch', {}, {txChainId: mode === 'demo' ? '0xa4b1' : '0x66eee'}, 'wrong_chain'],
    ['tx to other contract', {}, {txTo: '0x2222222222222222222222222222222222222222'}, 'wrong_recipient_contract'],
    ['transfer to wrong recipient', {}, {to: '0x3333333333333333333333333333333333333333'}, 'transfer_not_found'],
    ['transfer from someone else', {}, {from: '0x4444444444444444444444444444444444444444'}, 'transfer_not_found'],
    ['transfer too small', {}, {value: M.amount - 1n}, 'transfer_not_found'],
    ['no transfer log', {}, {noTransfer: true}, 'transfer_not_found'],
    ['no AuthorizationUsed', {}, {noAuth: true}, 'authorization_event_missing'],
    ['AuthorizationUsed wrong nonce', {}, {nonce: '0x' + 'ee'.repeat(32)}, 'authorization_event_missing'],
    ['accepted wrong network', {accepted: {...payloadFor(M).accepted, network: mode === 'demo' ? 'eip155:42161' : 'eip155:421614'}}, {}, 'invalid_network'],
    ['accepted wrong asset', {accepted: {...payloadFor(M).accepted, asset: mode === 'demo' ? MODES.mainnet.asset : MODES.demo.asset}}, {}, 'invalid_asset'],
    ['accepted wrong payTo', {accepted: {...payloadFor(M).accepted, payTo: '0x5555555555555555555555555555555555555555'}}, {}, 'invalid_pay_to'],
    ['wrong amount', {accepted: {...payloadFor(M).accepted, amount: '1'}}, {}, 'invalid_amount'],
    ['authorization to wrong recipient', {payload: {...payloadFor(M).payload, authorization: {...payloadFor(M).payload.authorization, to: '0x6666666666666666666666666666666666666666'}}}, {}, 'invalid_pay_to'],
    ['bad tx hash', {payload: {...payloadFor(M).payload, transaction: '0x1234'}}, {}, 'invalid_transaction_hash'],
  ];
  for (const [name, pOver, cOver, reason] of cases) {
    test(mode + ' rejects: ' + name, async () => {
      _resetUsedTx();
      const r = await verifySettlement(payloadFor(M, pOver), M, {fetchImpl: mockFetch(chainFor(M, cOver))});
      assert.equal(r.ok, false);
      assert.equal(r.reason, reason);
    });
  }
}
