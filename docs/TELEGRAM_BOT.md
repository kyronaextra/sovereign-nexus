# JANA on Telegram

A Telegram front-end for JANA, the Python tier of the Sovereign Nexus. It runs **inside the Nexus box** as part
of the JANA process: **long polling, no webhook, no hosted backend, no public server**. Testnet only
(Arbitrum Sepolia, x402JANA). Settlement is **off**.

```
Telegram  <--long polling-->  JANA bot (jana-brain/src/telegram_bot)
                                 |  gRPC (existing path)            loopback x402 payee gateway :58410
                                 v                                       ^ (IMPER's seller entry)
                         JANUS.RegisterDecree  +  IMPER/HERMES.SubmitDecree --> JANUS.VerifyAndSettle
```

JANA **never signs**. A send is a W4Roman decree that goes JANA -> JANUS (register) and JANA -> IMPER/HERMES -> JANUS
(verify, and sign only if `JANUS_SETTLEMENT_ENABLED` is on). The bot holds no private key and does not even load
`JANUS_SIGNER_PRIVATE_KEY`.

## 1. BotFather setup

1. In Telegram, talk to **@BotFather**, `/newbot`, pick a name and a username ending in `bot`. Copy the token.
2. Save it as a secret on the box, mode 600: `/home/box/secrets/jana-telegram.env` containing one line
   `TELEGRAM_BOT_TOKEN=...` (or set `TELEGRAM_BOT_TOKEN` in the process env). Never paste it in chat or git.
3. Start the bot, send it `/start` once. You are refused (you are not configured yet) and your numeric Telegram id is
   written to the **box log** (`telegram-bot.log`: `unauthorized /start from telegram user id=... set JANA_OWNER_TELEGRAM_ID=...`).
   It is never sent to the chat.
4. Put that id in `JANA_OWNER_TELEGRAM_ID` (e.g. in `telegram-data/bot.env`) and restart. Now only you get in.
5. Optional: `/setcommands` is done by the bot itself at startup. For the Mini App see section 5.

## 2. Environment

| Variable | Meaning |
|---|---|
| `TELEGRAM_BOT_TOKEN` | bot token (env, `/home/box/secrets/jana-telegram.env`, or `sovereign-nexus.env`). Never printed or logged. |
| `JANA_OWNER_TELEGRAM_ID` | the only Telegram user id the bot obeys. Unset = refuse everyone (and log first-contact ids). |
| `ARB_SEPOLIA_RPC_URL` | read-only RPC for `/balance`, `/receive` verification, `/status` (and JANUS's own checks). |
| `JANA_PAYER_ADDRESS` | PUBLIC address of the JANA hot wallet (= JANUS's signer address). JANUS refuses to sign for anyone else. |
| `JANA_BOT_MAX_PER_TX` / `JANA_BOT_MAX_DAILY` | caps in x402JANA, default `100` / `1000` (rolling 24 h). JANUS has its own caps (`janus-telegram.toml`); the stricter wins. |
| `JANUS_SETTLEMENT_ENABLED` | the bot's view of the switch (`/status`). The script forces `false`. JANUS is the authority. |
| `VENICE_API_KEY` | optional: turns on plain-text chat with JANA (section 6). Missing = chat off, commands unaffected. |
| `JANA_BOT_VENICE_MODEL` | optional Venice model id (default `llama-3.3-70b`). |
| `JANA_BOT_APP_URL` | https URL of the static Mini App page (section 5); or the first line of `telegram-data/app_url.txt` (re-read on every use). |
| `JANA_BOT_STATE_DIR` | where the bot keeps its SQLite (requests, sends, daily totals). Default `~/jana-telegram-data`; the script uses `/workspace/sovereign-nexus/telegram-data` (git-ignored). |
| `JANA_BOT_ENV_FILE` | `:`-separated env files to read (default: `sovereign-nexus.env`, then `jana-telegram.env`). Process env wins. |
| `IMPER_ADDR`, `JANUS_ADDR` | gRPC addresses (defaults `127.0.0.1:57051`, `127.0.0.1:57052`). |
| `HERMES_PRICES_URL` | HTTP URL of IMPER's read-only price feed (default `http://127.0.0.1:57053`). |
| `HERMES_PRICES_ADDR` | IMPER listen address for that feed (default `127.0.0.1:57053`; `off` disables it). |

Env files are parsed against an **allowlist of keys** (`config.py: ENV_FILE_KEYS`). `JANUS_SIGNER_PRIVATE_KEY` is not on it
and is skipped even if present in the process env.

## 3. Run it

```sh
pip install --require-hashes -r jana-brain/requirements-telegram.txt   # hashed lock; includes the runtime deps
scripts/telegram_bot.sh start     # JANUS (read-only RPC, settlement off) + IMPER/HERMES + the bot, in the background
scripts/telegram_bot.sh status
scripts/telegram_bot.sh check     # getMe only: prints @username, never the token
scripts/telegram_bot.sh stop
# or by hand, from jana-brain/src:   python -m telegram_bot      (and  python -m telegram_bot --check)
```

`start` launches every process from a clean environment (`env -i`): JANUS receives **only** the RPC URL (no signer key, so it
cannot sign even if the switch were flipped), IMPER receives nothing, the bot receives only its own env-file list. Logs:
`/workspace/sovereign-nexus/telegram-bot.log` (bot) and `telegram-data/{janus,imper}.log`. The bot's log goes through a
redactor and `httpx`/`telegram` loggers are held at WARNING (httpx would otherwise log the token inside request URLs).

## 4. Commands (owner only, private chat only)

| Command | What it does |
|---|---|
| `/start`, `/help` | greeting / list. |
| `/balance` | x402JANA and ETH of the JANA hot wallet. Read-only (`eth_call`, `eth_getBalance`). |
| `/receive <amount>` | creates an **x402 payment request**: a 402 challenge (`payTo` = JANA's address, amount, asset, chain, sha256 commitment) served by the loopback payee gateway at `/pay/<id>`, a wallet URI (EIP-681) and a QR image. Nothing is "received" until a real on-chain Transfer to that address is seen at 3 confirmations (matched by amount, after the request's block, one transfer per request). |
| `/payments` | received requests (pending / seen / received + tx), the bot's sends, and open parts from `janus-vault ledger-report` with **Lumina glyph traces** as JANUS emitted them (e.g. `S ↑ ◇ ↔ ⊛ ∅`). The bot never computes glyphs. |
| `/send <0xaddr> <amount> [token]` | builds the payment and replies with a summary and **Confirm / Cancel** buttons. Only an owner Confirm executes it. |
| `/status` | JANUS and IMPER reachable, chain RPC, settlement switch, caps and used, chat on/off. |
| `/price [symbol\|polymarket <slug>]` | Read-only live quotes (Coinbase including JITOSOL/VVV, Polymarket, Arbitrum WETH/USDC). Owner and authorized sellers. The owner also sees a Coinbase balance snapshot (never shown to sellers or payers; stale snapshots are labeled stale). Stale quotes are labeled stale, never live. No trading. See `docs/PRICE_FEEDS.md`. |
| `/app` | opens the Mini App (section 5). |

**Send safety.** Refused: anything but a 0x address; zero/burn address; the token contract; JANA's own wallet; amounts with more
than 6 decimals (never trimmed); over the per-tx cap; over the rolling daily cap (re-checked at Confirm and reserved atomically);
any token not on the allowlist; any mainnet token (Arbitrum One USDC/WETH are on the allowlist but inert); any allowlisted token
that is not x402JANA (the bot only sends x402JANA); everything if JANUS's config has `allow_mainnet = true`. Confirmations
are single-use, owner-bound and expire (120 s). With settlement off, Confirm only **verifies** and the reply shows `∅`
("verified, NOT sent"). A tx hash and Arbiscan link are shown only when JANUS returns a real one; a "confirmed" receipt without
a hash is reported as not sent. If the gateway fails mid-flight the status is **unknown** (and counts toward the cap).

**How `/send` rides the existing path.** The W4Roman vocabulary has no "transfer" intent yet, so a send is a decree on the
purchase path (`purchase_data` / `price_feed` placeholder) with the **merchant pinned to the destination**. IMPER's static seller
entry is the bot's loopback payee gateway (`/asset/<asset>`), which answers only for decrees the bot itself registered after
your Confirm, quoting `payTo` = your destination. JANUS verifies (symmetry + its own on-chain check) and, if enabled, signs.
Settlement in this repo is a payer-signed ERC-20 `transfer`; the EIP-3009 `transferWithAuthorization` helper exists in
`janus-vault/src/eip3009.rs` but is not on the settlement path, so the bot does not use it.

## 4a. Roles (owner, sellers, payers)

Three roles. Unknown users never see other people's requests, the owner's balance, or settings.

| Role | Who | What they can do |
|---|---|---|
| **Owner** | `JANA_OWNER_TELEGRAM_ID` | Everything: /send (with Confirm), /balance, /receive, /payments, /status, /price, /app, Venice chat, and seller admin (`/addseller`, `/removeseller`, `/sellers`). |
| **Authorized seller** | Allowlist in `telegram-data/jana-bot.sqlite` (never in git). The owner adds someone who has already sent `/start` with `/addseller <telegram id or @username>`. | `/setwallet <0xaddr>` (EIP-55 checksum, Arbitrum Sepolia), `/receive`, `/payments` (their requests only), `/status` (no owner wallet), `/price` (read-only quotes), `/help`. **Never** `/send`, `/balance`, settings, the Mini App, or Venice chat (chat stays owner-only). |
| **Payer** | Anyone else | Only pay: `/pay <request id>` or the deep link `https://t.me/JANAX402_bot?start=pay_<requestid>`. That shows that one request's amount, pay-to addresses, QR(s) and status. Everything else gets a polite refusal. Request ids are 32 hex characters (128 bits), unguessable; a wrong id always looks the same. |

### Seller payouts (non-custodial 95/5)

The bot **never holds, pools or withdraws** seller funds. There is no seller balance and no withdrawal command.

A seller's `/receive <amount>` asks the payer to make **two** x402JANA transfers on Arbitrum Sepolia:

* **95%** to the seller's own wallet (`/setwallet`)
* **5%** platform fee to `JANA_FEE_ADDRESS` (default: the owner's payee `JANA_PAYER_ADDRESS`). `JANA_FEE_BPS` defaults to `500` (= 5%).

Split math uses exact integers in 6-decimal base units (never floats, never trimmed):

    seller_units = amount_units * (10000 - fee_bps) // 10000
    fee_units    = amount_units - seller_units

Any remainder of the division goes to the **fee** side. Amounts that would leave either leg at 0 are refused (at 500 bps the minimum is 2 base units = 0.000002 x402JANA, which splits 1 + 1).

The request is `received` only when **both** transfers have a real tx at 3 confirmations. If only one leg is confirmed it stays **partial** and shows the Lumina glyph `⚬`. When both have arrived the display glyph is `⚭`. Owner-created `/receive` is not split: 100% goes to the owner payee.

## 5. The Mini App (serverless)


`jana-brain/telegram_app/` is a **pure static page** (HTML + JS + CSS, no backend, no API, no network calls: its CSP is
`connect-src 'none'`). Tabs: Balance, Receive (QR), Payments (ledger + glyph traces), Send.

* **bot -> page:** the bot opens the page from a reply-keyboard button (`/start`, `/app`, `/receive`) whose URL carries a
  read-only **snapshot in the URL fragment** (`#d=<base64url json>`: balance, status, recent payments, the latest receive QR
  as a bit matrix). A fragment is never sent to the static host. It is a snapshot, not live: the page's refresh button asks the
  bot for a new one.
* **page -> bot:** forms call `Telegram.WebApp.sendData(...)`. Telegram delivers it to the bot as a message from the real,
  authenticated user, so no `initData` HMAC check or API is needed. The bot accepts only `receive`, `send`, `refresh`,
  only from the owner in a private chat, runs them through **the same service as the typed commands**, and a send still ends with the
  Confirm button in the chat. The page cannot move money.
* `sendData` only works for Mini Apps opened from a **keyboard button**, so there is no menu-button app.

**Hosting.** The page needs an `https` URL and nothing else; the bot does not serve it. Options, all free and static, **nothing
is published by this repo**:
GitHub Pages (publish the contents of `jana-brain/telegram_app/` from a branch or `/docs`; relative asset paths work under a
project sub-path), Cloudflare Pages, Netlify, or any web server. Then set `JANA_BOT_APP_URL=https://.../` (or write it to
`telegram-data/app_url.txt`; it is re-read on every use) and send `/app`. For a throwaway demo you can serve the folder locally
(`python3 -m http.server -d jana-brain/telegram_app --bind 127.0.0.1 58412`) behind a quick tunnel. On the build box a
`cloudflared` quick tunnel did **not** work (outbound TCP/UDP 7844 and ssh are blocked by the egress proxy), so no demo URL
exists yet.

## 6. Chat with JANA (Venice)

Plain text (not starting with `/`) from the owner is a chat with JANA through the Venice AI API
(`https://api.venice.ai/api/v1/chat/completions`, OpenAI-compatible) with a short JANA persona. Needs `VENICE_API_KEY`; without
it the bot answers "Chat is off" and every command keeps working.

* The model gets **no tools and no access to the service**: its output is only displayed (`venice.py` imports neither the
  service nor the gateway; a test enforces it). It cannot send, receive, or change caps or settlement.
* At most it can *suggest* one `/send 0xADDRESS AMOUNT` line. The bot then shows a **Prepare this send** button, which runs the
  normal `/send` path (parse, caps, allowlist, address rules) and ends in the usual **Confirm / Cancel**. Prepare is single-use,
  owner-bound, expires in 5 minutes. Malformed suggestions, other tokens, and extra text are not offered.
* Only the owner's own chat text is sent: never balances, the wallet, the ledger, env or keys. Text that looks like a secret
  (64-hex key, bot token, API key, 12/15/18/24-word recovery phrase, or a known secret value) is **not forwarded**.
  Replies are redacted, truncated, and rate-limited (30 calls/hour).
* Tested with a mocked Venice client, including a prompt-injection reply that tries to send, request, flip settlement and fake a
  confirmation: nothing executes.

## 7. Safety model, in short

* Owner-only by Telegram user id, private chat only; strangers get "Not authorized", their id only in the box log.
* No key in the bot; no key in JANUS's environment while settlement is off; secrets are never printed, logged, echoed or
  committed (redactor on replies and logs; tested with the token, RPC URL, signer key and Venice key in the environment).
* Testnet only (421614); mainnet refused in the bot and by JANUS config. Settlement off until Kyleigh says otherwise, then for
  one supervised run (docs/OPERATIONS.md).
* Truth rule: no "sent / received / settled" without a real tx hash or chain record.

## 8. Tests

`jana-brain/tests/test_telegram_bot.py` (fake Telegram layer, mocked gateway, fake JSON-RPC, mocked Venice; run with the JANA
pytest) and `scripts/e2e_telegram.sh` (the bot's service against the real JANUS + IMPER on a mock chain, settlement off; part of
`scripts/run_all_tests.sh`).
