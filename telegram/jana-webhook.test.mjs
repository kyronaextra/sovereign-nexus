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
