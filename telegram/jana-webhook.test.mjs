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
  assert.ok(pr.resource.url.endsWith('/x402-test'));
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
