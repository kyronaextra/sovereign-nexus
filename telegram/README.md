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

## /x402-test (HTTP 402 test route, testnet, test mode)

- `GET /x402-test` with no payment header: **402** + `PAYMENT-REQUIRED` header (base64 JSON, x402 v2) offering the exact scheme on Arbitrum Sepolia (`eip155:421614`), asset x402JANA `0x4D9b4ea6B9B2E629617dd3309FA90aaC6368c6Bc`, amount `1000000` (1 token, 6 decimals), payTo `0x725EfEaD9694CD0caD820a8ba9A32567C851242B`.
- With `PAYMENT-SIGNATURE` (or `X-PAYMENT`): **200** test mode, `verified: false`, `settled: false`, payload echoed, `PAYMENT-RESPONSE` marked test mode. Nothing is verified or settled and no funds move.
- `OPTIONS /x402-test`: 204 with CORS headers.

## /x402-test modes

- `GET /x402-test` or `?mode=prototype` — **Test prototype** (default). Arbitrum Sepolia x402JANA. Signature only: a PAYMENT-SIGNATURE gets 200 test mode, `verified:false`, `settled:false`.
- `?mode=demo` — **Real demo**. Arbitrum Sepolia x402JANA, amount `1000000`. The payer's own wallet broadcasts `transferWithAuthorization`; the retry payload carries `payload.transaction` (tx hash).
- `?mode=mainnet` — **Mainnet**. Arbitrum One (`eip155:42161`) native USDC `0xaf88d065e77c8cC2239327C5EDb3A432268e5831`, amount `10000` ($0.01). Same self-submit flow.
- Amounts are the constants `DEMO_AMOUNT` and `MAINNET_AMOUNT` in `telegram/x402-test.mjs`.
- Settling modes verify read-only: receipt exists and status 1, chain id matches, tx to the token, Transfer from `authorization.from` to payTo of at least the amount, `AuthorizationUsed` for that authorizer and nonce, tx hash not used before (in-memory; resets on restart). Pass: 200 `verified:true`, `settled:true`. Fail: 402 with `errorReason`.
- `payload.transaction` is an extension field for client-submitted settlement; the x402 v2 exact EVM payload defines only `signature` and `authorization`.
- The server holds no keys and never signs, relays, or sends transactions.
