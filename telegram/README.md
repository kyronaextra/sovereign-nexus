# JANAX402 Telegram preview on Render

This webhook handles private-chat `/start`, `/help`, `/app`, and `/status`. It links the existing public website and Telegram Mini App. It does not touch a wallet, process payment commands, or claim a receipt. It does not require a bot token in Render: Telegram executes the reply method returned by the webhook.

- Build: `node --test telegram/jana-webhook.test.mjs`
- Start: `node telegram/jana-webhook.mjs`
- Health: `GET /healthz`
- Webhook: `POST /telegram/webhook`
- Secret: `TELEGRAM_WEBHOOK_SECRET`, 32–256 letters, digits, underscores or hyphens. Do not commit it.

## Activate from Git Bash

Check whether the bot already has a webhook or a polling worker before replacing either. Stop an existing poller only as part of an intentional migration. If an existing webhook points somewhere else, retain that URL for rollback and do not switch it until the owner approves the cutover. Do not drop pending updates.

1. Generate a secret locally with `openssl rand -hex 32` and put it in the Render service's Environment settings as `TELEGRAM_WEBHOOK_SECRET`. Wait for redeploy and verify the health response shows `webhook_configured: true`.
2. In Git Bash (Node 20+), run the check from the repository root. Use the actual Render URL. The script refuses a token for any other bot, and refuses to replace a different webhook.

```bash
read -rsp 'BotFather token: ' TELEGRAM_BOT_TOKEN; echo
export TELEGRAM_BOT_TOKEN
node telegram/register-webhook.mjs https://YOUR-SERVICE.onrender.com/telegram/webhook --check
```

After confirming there is no other worker to stop and the Render secret is set:

```bash
read -rsp 'Render webhook secret: ' TELEGRAM_WEBHOOK_SECRET; echo
export TELEGRAM_WEBHOOK_SECRET
node telegram/register-webhook.mjs https://YOUR-SERVICE.onrender.com/telegram/webhook --activate
unset TELEGRAM_BOT_TOKEN TELEGRAM_WEBHOOK_SECRET
```

3. Send `/status` to [@JANAX402_bot](https://t.me/JANAX402_bot) in Telegram, then `/app`. The status must say payments are not connected until a verified payment backend is wired.

[Telegram webhook reference](https://core.telegram.org/bots/api#setwebhook) · [Telegram Mini Apps](https://core.telegram.org/bots/webapps)
