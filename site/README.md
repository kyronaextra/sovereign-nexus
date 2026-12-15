# JANA X402

The single public homepage for Sovereign Nexus. The utility design is the canonical release; Noir is an offline visual prototype until it is integrated and evidence-checked.

The site is plain HTML, CSS, and JavaScript. It has no backend, no accounts, and no secrets. Market figures and token transfers are read in the browser from public endpoints. Nothing on the site sells a token, connects a wallet, or settles a payment.

## Safety and glossary

Experimental. Testnet only. Settlement off by default. Verification is not a payment sent. JANA compiles a W4Roman Decree and registers it with JANUS; HERMES (legacy IMPER, `imper-command/`) negotiates HTTP 402 and submits a proposal; JANUS performs Symmetry Verification and returns a typed Receipt. Current registration is unauthenticated and storage is in-memory. See the [root README](../README.md) for release gates A–C. The core target is one controlled traffic-data seller via the existing CLI, then the Telegram interface once proven.

## Pages

| Path | What it is |
| --- | --- |
| `/` | Canonical public home: architecture, single vertical, receipt semantics, safety and release gates |
| `/markets/` | Live read-only Coinbase candles and Polymarket probabilities |
| `/streamers/` | OBS overlay builder and a simulated x402 access flow |
| `/overlay/` | Transparent browser source for OBS |
| `/tracker/` | Where's JANA: testnet holder and transfer tracker |
| `/health.txt` | Plain `ok` response for uptime checks |

The Telegram bot is [@JANAX402_bot](https://t.me/JANAX402_bot). x402JANA is a testnet ERC-20 on Arbitrum Sepolia (chain 421614) at `0x4D9b4ea6B9B2E629617dd3309FA90aaC6368c6Bc`. Settlement is off by default. This site does not claim that any payment has been sent.

A separate public static Telegram mini app lives at [kyronaextra/jana-app](https://github.com/kyronaextra/jana-app). The GitHub owner named on the site is kyronaextra.

All non-home utility and research pages are legacy/auxiliary, not core product claims; they are not linked from the homepage. Do not advertise them as operational commerce or proof of settlement. Legacy content remains in the publish directory pending archival and route review. The Noir policy simulator is not Rust verifier evidence.

## Run locally

From `site/` (from the repository root, prefix both paths with `site/`):

```sh
sh scripts/check.sh
python3 -m http.server 47321 --bind 0.0.0.0 --directory public
```

Open `http://127.0.0.1:47321/`. `scripts/check.sh` confirms the publish files exist and, when Node 18+ is available, syntax-checks the scripts and runs the logic tests in `scripts/check-logic.js`.

## Optional placeholders

`public/js/config.js` ships with empty strings. Do not commit keys.

- `hermesBaseUrl` — optional read-only HERMES base URL. If a public market API fails in the browser, the page tries `GET {hermesBaseUrl}/prices`. Leave it empty to use the public APIs only.
- `unlockUrl` — optional x402 demo endpoint. The streamer page sends one `GET` and, if the response is HTTP 402, shows the terms. It never posts a payment and never asks a wallet to sign.
- `etherscanApiKey` — leave empty. The tracker works through public Arbitrum Sepolia RPCs. A visitor can store an Etherscan API key in their own browser; that value is not written to the repo.
- `arbitrumSepoliaRpcs` — public RPCs tried in order for chain id, `totalSupply()`, and chunked `eth_getLogs`.

### `GET /prices` shape

```json
{
  "updatedAt": "2026-12-02T22:00:00Z",
  "coinbase": {
    "BTC-USD": {
      "price": "59000.00",
      "time": "2026-12-02T22:00:00Z",
      "volume": "10.5",
      "candles": [[1700000000, 100, 110, 102, 108, 1.2]]
    }
  },
  "polymarket": [
    {
      "title": "Event title",
      "slug": "event-slug",
      "volume24hr": 1000,
      "outcomes": [{ "label": "Yes", "price": 0.62 }]
    }
  ]
}
```

Candle rows follow the Coinbase Exchange order: time, low, high, open, close, volume. Time is seconds or milliseconds.

### Overlay query string

`/overlay/?pairs=BTC-USD,ETH-USD&markets=event-slug&limit=3&theme=dark&refresh=30`

`theme=clear` drops the card fill for a transparent OBS source. Add `preview=1` only when you want the checkerboard preview; do not put that on the OBS URL.

## Deploy on Render

Static sites on Render use `type: web` and `runtime: static` in a Blueprint. They are served from the CDN and do not take a compute `plan`. Bandwidth and build minutes count against the workspace allowances described on [Render's pricing page](https://render.com/pricing). Free-plan limits are summarized at [Render free](https://render.com/docs/free).

This Blueprint is `site/render.yaml`. Render looks for `render.yaml` at the repository root by default, so a Blueprint has to be pointed at this path.

1. Push this repo to GitHub, GitLab, or Bitbucket.
2. In the Render Dashboard, choose **New → Blueprint**.
3. Connect the repository. Set **Blueprint Path** to `site/render.yaml`.
4. Apply the Blueprint. It creates one static site named `janax402` on the free static CDN. The service sets `rootDir: site`, so the build command `sh scripts/check.sh` and the publish directory `public` stay relative to `site/`.
5. When the deploy is live, open the `onrender.com` URL and request `/health.txt`. The body starts with `ok`.

To create the site without a Blueprint: **New → Static Site**, set **Root Directory** to `site`, build command `sh scripts/check.sh`, publish directory `public`. No environment variables and no secret files. Do not attach a compute plan; static sites stay on the free static tier.

There is no service to bind to a port in production. The local Python server is only for preview.

## What the tracker does

Where's JANA reads `totalSupply()` and `Transfer` logs for the testnet token. Holder balances are the replay of those logs, not a second ledger. The flow diagram uses a logarithmic ribbon thickness so a large mint does not hide smaller movements; the table next to it has the exact amounts. Addresses are shortened and pseudonymous. If the public RPC stops early, the page says the index is incomplete instead of pretending the shares are final.
