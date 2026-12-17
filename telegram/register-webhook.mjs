// Run locally. Do not put the BotFather token in source, logs, or Render.
const token = process.env.TELEGRAM_BOT_TOKEN ?? '';
const secret = process.env.TELEGRAM_WEBHOOK_SECRET ?? '';
const target = process.argv[2];
const mode = process.argv[3] ?? '--check';

async function telegram(method, payload) {
  const r = await fetch('https://api.telegram.org/bot' + token + '/' + method, {
    method: 'POST', headers: {'content-type': 'application/json'},
    body: JSON.stringify(payload ?? {}), signal: AbortSignal.timeout(10000),
  });
  const data = await r.json();
  if (!r.ok || !data.ok) throw new Error(method + ' failed (HTTP ' + r.status + ').');
  return data.result;
}

async function main() {
  if (!/^\d+:[A-Za-z0-9_-]{20,}$/.test(token)) throw new Error('Set TELEGRAM_BOT_TOKEN locally.');
  if (!/^https:\/\/[a-z0-9-]+\.onrender\.com\/telegram\/webhook$/.test(target ?? ''))
    throw new Error('Pass the exact Render HTTPS /telegram/webhook URL.');
  if (mode !== '--activate' && mode !== '--check') throw new Error('Use --check or --activate.');
  const bot = await telegram('getMe');
  if (bot.username?.toLowerCase() !== 'janax402_bot') throw new Error('Token belongs to a different bot.');
  const active = await telegram('getWebhookInfo');
  if (active.url && active.url !== target) throw new Error('Another webhook is active. No change made.');
  if (mode === '--check') {
    console.log(active.url ? 'JANA already points to this URL.' : 'No webhook registered. Check for an existing polling worker before activation.');
    return;
  }
  if (!/^[A-Za-z0-9_-]{32,256}$/.test(secret)) throw new Error('Set the same TELEGRAM_WEBHOOK_SECRET as Render.');
  const health = await fetch(new URL('/healthz', target), {signal: AbortSignal.timeout(15000)});
  const status = await health.json();
  if (!health.ok || status.service !== 'janax402-telegram' || status.webhook_configured !== true)
    throw new Error('Render is not ready. Deploy the webhook secret first.');
  await telegram('setWebhook', {url: target, secret_token: secret, allowed_updates: ['message'], drop_pending_updates: false});
  const next = await telegram('getWebhookInfo');
  if (next.url !== target) throw new Error('Telegram did not report the installed webhook.');
  console.log('JANA webhook registered. Send /status in Telegram to verify delivery.');
}

try { await main(); }
catch(e) {
  // Native fetch errors may contain a request URL. Only report messages we generated.
  const safe = /^(Set |Pass |Use |Token |Another |Render |Telegram did not |getMe failed|getWebhookInfo failed|setWebhook failed)/.test(e.message);
  console.error(safe ? e.message : 'Telegram or Render request failed; no credentials printed.');
  process.exitCode = 1;
}
