import { createServer } from 'node:http';
import { timingSafeEqual } from 'node:crypto';
import { pathToFileURL } from 'node:url';
import { isX402Path, handleX402 } from './x402-test.mjs';

const site = 'https://janax402.onrender.com/';
const miniApp = 'https://kyronaextra.github.io/jana-app/';
const secretHeader = 'x-telegram-bot-api-secret-token';

function matches(expected, supplied) {
  if (typeof supplied !== 'string') return false;
  const a = Buffer.from(expected);
  const b = Buffer.from(supplied);
  return a.length === b.length && timingSafeEqual(a, b);
}

async function parseUpdate(req) {
  const chunks = [];
  let size = 0;
  for await (const chunk of req) {
    size += chunk.length;
    if (size > 64 * 1024) return null;
    chunks.push(chunk);
  }
  try { return JSON.parse(Buffer.concat(chunks).toString('utf8')); }
  catch { return null; }
}

function replyFor(update) {
  const message = update?.message;
  const chat = message?.chat;
  if (chat?.type !== 'private' || !Number.isSafeInteger(chat.id) ||
      message.from?.id !== chat.id || message.from.is_bot !== false) return null;

  const text = typeof message.text === 'string' ? message.text.trim() : '';
  const command = text.split(/\s+/, 1)[0].toLowerCase();
  if (command === '/app') {
    const snapshot = Buffer.from(JSON.stringify({t: Math.floor(Date.now() / 1000)})).toString('base64url');
    return {
      text: 'Open the JANA Mini App. Wallet balances and payments are not connected to this preview.',
      reply_markup: {keyboard: [[{text: 'Open JANA', web_app: {url: miniApp + '#d=' + snapshot}}]], resize_keyboard: true},
    };
  }
  if (command === '/start' || command === '/help') return {
    text: 'JANA on JANAX402. Open the official site or send /app for the Mini App. Send /status to see what is connected.',
    reply_markup: {inline_keyboard: [[{text: 'Official JANAX402 site', url: site}]]},
  };
  if (command === '/status' || message.web_app_data) return {
    text: 'Telegram preview is online. The payment engine and receipt ledger are not connected to this bot yet. No payment was made.',
  };
  return null;
}

export function makeServer({secret = process.env.TELEGRAM_WEBHOOK_SECRET ?? ''} = {}) {
  const ready = /^[A-Za-z0-9_-]{32,256}$/.test(secret);
  return createServer(async (req, res) => {
    function send(code, body) {
      res.writeHead(code, {'content-type': 'application/json; charset=utf-8', 'cache-control': 'no-store'});
      res.end(JSON.stringify(body));
    }
    if (req.method === 'GET' && (req.url === '/' || req.url === '/healthz'))
      return send(200, {service: 'janax402-telegram', webhook_configured: ready, payments: 'not_connected'});
    if (isX402Path(req.url)) return handleX402(req, res);
    if (req.url !== '/telegram/webhook' || req.method !== 'POST') return send(404, {ok: false});
    // Verify the shared secret before parsing untrusted update data.
    if (!ready || !matches(secret, req.headers[secretHeader])) return send(403, {ok: false});
    if (!String(req.headers['content-type']).toLowerCase().startsWith('application/json'))
      return send(415, {ok: false});
    try {
      const update = await parseUpdate(req);
      if (!Number.isSafeInteger(update?.update_id)) return send(400, {ok: false});
      const reply = replyFor(update);
      // Telegram executes the method in the webhook response. This service holds no bot token.
      return send(200, reply ? {method: 'sendMessage', chat_id: update.message.chat.id, ...reply} : {ok: true});
    } catch {
      if (!res.destroyed) send(400, {ok: false});
    }
  });
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href)
  makeServer().listen(Number(process.env.PORT || 10000), '0.0.0.0');
