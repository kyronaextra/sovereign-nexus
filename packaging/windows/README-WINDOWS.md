# JANA on your Windows PC

This runs the whole Sovereign Nexus stack on your own computer instead of on the Grok Bot box:

- **JANA** - the Python brain and the Telegram bot (@JANAX402_bot). Chat goes through your Venice key (uncensored model).
- **HERMES** (also called IMPER) - the Go gateway, with the read-only live price feeds.
- **JANUS** - the Rust vault, with **settlement OFF**. Nothing can be sent. There is no private key anywhere in this folder.

It is **testnet only** (Arbitrum Sepolia, the x402JANA test coin). Everything listens on `127.0.0.1` (your PC only), so nothing is open to the internet.

## What you need

- Windows 10 or 11, 64-bit, with internet.
- **Python 3.11 or newer** (3.12 or 3.13 is best). Get it from <https://www.python.org/downloads/windows/>. On the first screen of the installer, tick **"Add python.exe to PATH"**.
- Your **Telegram bot token** (from @BotFather, for @JANAX402_bot) and your **Venice API key**. You type these into a file on your own PC. Never paste them into a chat.

## Steps

1. **Unzip** `JANA-Nexus-windows.zip` somewhere simple, for example `C:\JANA`.
   (Best: right-click the zip, Properties, tick **Unblock**, OK, then unzip.)
2. Open the folder. **Copy `.env.example` to a new file called `.env`** (same folder). Open `.env` in Notepad and fill in:
   - `TELEGRAM_BOT_TOKEN=` your BotFather token
   - `VENICE_API_KEY=` your Venice key

   Leave the other lines as they are. Save.
3. **Run setup once:** double-click `setup.cmd`.
   (Or in PowerShell: `powershell -ExecutionPolicy Bypass -File .\setup.ps1`.) It checks Python, builds a private `.venv` folder and installs the packages. It needs internet and takes about a minute.
4. **Start JANA:** double-click `start.cmd` (or `.\start.ps1`). It starts the three parts hidden in the background. Then message @JANAX402_bot on Telegram: `/status`.
5. **Check on it any time:** `status.cmd` (or `.\status.ps1`; add `-Check` to confirm the bot token works).
6. **Stop it:** `stop.cmd` (or `.\stop.ps1`).

Logs are in `data\logs\`. Your bot's database and the JANUS ledger are in `data\`. Both stay on your PC.

## IMPORTANT: only one copy of the bot at a time

Telegram only lets **one** program poll a bot token at once. If the copy on the Grok Bot box is still running when you start this one, the two fight each other and both stop getting messages (the log says `409 Conflict`, and `status` will warn you).

When you switch over: **have the box copy stopped first, then run `start`** here. (Ask Grok Bot to stop its copy. This package does not and cannot do that for you.) To switch back, run `stop` here first.

## Safety, in plain words

- **Settlement is forced OFF** by `start.ps1` every time, whatever is written in `.env`. This package cannot send money.
- `start.ps1` **refuses to start** if your `.env` contains anything that looks like a private key or recovery phrase.
- The vault (JANUS) only gets the read-only RPC address. It never sees your bot token or Venice key. HERMES gets no secrets at all.
- Only Telegram user `5592209382` (you) is obeyed.
- The bot data holds Telegram chat records. Do not share the `data\` folder or `.env`.

## If something goes wrong

| Problem | Fix |
|---|---|
| "Python 3.11 or newer was not found" | Install Python from python.org, tick "Add to PATH", run setup again. |
| Windows says "protected your PC" / SmartScreen on `.exe` or `.cmd` | These programs are not code-signed. Click **More info, Run anyway** (only for files from your own zip). If an antivirus quarantines `hermes.exe` or `janus-vault.exe`, restore them / add the folder as an exception, then run `setup` again. |
| "running scripts is disabled" | Use the `.cmd` files, or the long form `powershell -ExecutionPolicy Bypass -File .\start.ps1`. |
| "Port 57052 ... already in use" | Something else (or an old copy) is running. Run `stop`, or restart the PC. |
| Bot does not answer | Run `status`. Look at `data\logs\bot.err.log`. `409 Conflict` means another copy is polling (see above). |
| Chat says Venice unavailable | Check `VENICE_API_KEY` in `.env`, then `stop` and `start`. |
| `/price` shows no Coinbase balance | Normal here: the Coinbase balance snapshot is made on the box and is not part of this package. Live prices still work. |

## What is inside

```
bin\hermes.exe  bin\janus-vault.exe     the Go gateway and Rust vault (Windows x64)
jana-brain\src                          the Python brain + Telegram bot
shared-proto\generated\python           protocol files the brain uses
config\hermes.json  config\janus.toml   gateway and vault settings (loopback, settlement off, x402JANA allowlist only)
.env.example                            copy to .env and fill in
setup / start / stop / status  (.ps1 and .cmd)
docs\                                   background docs (TELEGRAM_BOT.md etc.)
```

Updating later means getting a new zip and copying your `.env` and `data\` folder into it.
