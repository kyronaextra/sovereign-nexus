# Read-only live price feeds

IMPER/HERMES exposes a **read-only** HTTP quote feed to the JANA Telegram bot. There is no
trading, no signing, no order placement, and no authenticated session to any venue.

```
Telegram  /price
    -> JANA bot (Python)  telegram_bot/prices.py
        -> IMPER/HERMES  GET http://127.0.0.1:57053/prices
            -> Coinbase Exchange public ticker
            -> Polymarket Gamma public markets
            -> Arbitrum One Uniswap v3 slot0 (public RPC)
            -> x402JANA note (no market)
            -> Robinhood: not connected
```

Settlement, JANUS signing, and the x402 payment path are untouched. Stale or failed quotes are
flagged `stale` / `error` with `live=false` and are never formatted as live in Telegram.

## Endpoints (loopback)

Default listen: `127.0.0.1:57053` (`HERMES_PRICES_ADDR`, or `off` to disable).

| Method | Path | Meaning |
|---|---|---|
| GET | `/prices` | Default board (Coinbase ETH/BTC/USDC/SOL/JITOSOL/VVV, Polymarket top 5 by 24h volume, Arbitrum WETH/USDC, x402JANA note, Robinhood status). |
| GET | `/prices?symbol=ETH` | One symbol (`ETH`, `BTC`, `USDC`, `SOL`, `JITOSOL`, `VVV`, `WETH`, `x402JANA`). ETH also includes the on-chain WETH/USDC quote. |
| GET | `/prices?source=polymarket&slug=<slug>` | One Polymarket market. |
| GET | `/health` | Per-source health only. |
| POST / anything else | — | `405 Method Not Allowed`. |

JSON fields of note: `live`, `stale`, `status`, `price` (omitted when not a usable number),
`as_of` / `fetched_at` (UTC), `trading` (always `false`).

A standalone process exists at `imper-command/cmd/pricesfeed` for smoke tests (no JANUS).

## Sources

### Coinbase (public, no auth)

`GET https://api.exchange.coinbase.com/products/<pair>/ticker` for `ETH-USD`, `BTC-USD`,
`SOL-USD`, `JITOSOL-USD`, and `VVV-USD`. **There is no `USDC-USD` product on Coinbase Exchange** (Exchange returns
`{"message":"NotFound"}`, confirmed 2026-12-02). For USDC-USD only, the feed falls back to the
public retail spot API `https://api.coinbase.com/v2/prices/USDC-USD/spot` and labels the quote as
a Coinbase **spot** price, never as an Exchange ticker.



## Coinbase balance snapshot (owner only)

The bot process **cannot call Coinbase MCP**. `/price` for the **owner** also shows a
read-only *snapshot* of Coinbase cash and crypto balances, plus the agent x402 daily
limit, read from a local file:

`JANA_BOT_COINBASE_SNAPSHOT` or, by default, `<JANA_BOT_STATE_DIR>/coinbase-balances.json`
(on the box: `/workspace/sovereign-nexus/telegram-data/coinbase-balances.json`).

Rules:

- **Sellers and payers never see this block.** Public tickers stay visible to sellers.
- The file holds only currency, available/hold amounts, and limit figures. **No secrets,
  no account or portfolio UUIDs.** The writer refuses to save a document that still
  contains a UUID.
- Numbers are never invented. A missing or invalid file says a refresh is needed.
- Even a fresh file is labeled a **snapshot, not a live ticker**. After
  `JANA_BOT_COINBASE_SNAPSHOT_TTL` (default 15 minutes) it is **STALE, not current**
  and the text asks for a new MCP refresh. Stale figures may still be shown, clearly
  marked stale.
- Approximate USD values for crypto holdings are shown only when a **live** public
  quote for that asset is in the same `/price` report.

### How to refresh

1. From a session with the Coinbase MCP connected, call **only** the read-only tools
   `coinbase_balance` (default portfolio) and `coinbase_agent_controls_get`.
   Never `convert_execute`, order create/edit/cancel, `transfer`, `x402_pay`, or
   `x402_fetch`.
2. Write the sanitized snapshot:

```sh
python3 scripts/write_coinbase_snapshot.py \
    --balance-json /tmp/cb-balance.json \
    --controls-json /tmp/cb-controls.json \
    --out /workspace/sovereign-nexus/telegram-data/coinbase-balances.json
```

(or pipe `{"balance": ..., "controls": ...}` on stdin). The script strips identifiers
and writes mode 600.

### Proposed routine

Because the bot cannot refresh itself, a scheduled routine (every 15 minutes, or when
the owner hits `/price` and the snapshot is stale) should: run those two MCP reads,
run `write_coinbase_snapshot.py`, and stop. No trading. If Coinbase MCP is not
connected in that session, leave the existing file and let `/price` mark it stale.

### Polymarket (public, no auth)

Gamma API `https://gamma-api.polymarket.com/markets?closed=false&order=volume24hr&ascending=false&limit=5`
and `.../markets?slug=<slug>`. Yes/No markets include both outcome prices. Multi-outcome markets
list each outcome and are not labeled Yes/No.

### Robinhood — blocked (needs connector/account)

Official crypto market data (`docs.robinhood.com/crypto/trading`,
`GET /api/v1/crypto/marketdata/best_bid_ask`) requires a signed-in Robinhood Crypto API key
(`x-api-key`, `x-signature`, `x-timestamp`). That is not wired, and this feed will not log in.

A 2026-12-02 no-auth probe also saw:

- `api.robinhood.com/quotes/?symbols=BTC` — an **equity** named BTC, not Bitcoin.
- `api.robinhood.com/marketdata/forex/quotes/BTCUSD/` — returned a BTC mark, but it is an
  **undocumented** path, not an official public API.

We do not call unofficial endpoints (no scraping, no login). The Robinhood row is always
`needs_connector` and never `live`.

### Arbitrum (on-chain, public RPC)

Uniswap v3 WETH/USDC 0.05% pool on **Arbitrum One**:
`0xC6962004f452bE9203591991D15f6b388e09E8D0`
(token0 official WETH `0x82aF49447D8a07e3bd95BD0d56f35241523fBab1`, token1 native USDC
`0xaf88d065e77c8cC2239327C5EDb3A432268e5831`). Price is from `slot0` (`sqrtPriceX96`) via
`eth_call`. Default RPC is `https://arb1.arbitrum.io/rpc`, overridable with
`PRICES_ARB_ONE_RPC_URL` (do not reuse a key-bearing Sepolia URL).

**x402JANA** has no market price. It is a test token on Arbitrum Sepolia. The feed returns
`no_market` and does not invent a number.

## Caching, timeouts, freshness

- Cache TTL: 12 seconds (`PRICES_CACHE_TTL`, 10–15s is the intended band).
- Per-request timeout: 4 seconds (`PRICES_TIMEOUT`).
- Within TTL, a cached successful quote is `live`.
- After TTL, a failed refresh of a previously good quote is returned as `stale` / `live=false`
  with an explicit "STALE, not a live price" line. A source with no successful cache is
  `error` / `unavailable` and has no price.
- Per-source health is included on every `/prices` and `/health` response.

## Telegram

`/price [symbol|polymarket <slug>]` is allowed for the **owner** and, once seller roles land from
`feat/jana-telegram`, for **authorized sellers** (`Service.is_seller`). Everyone else is refused.
Each line is tagged LIVE or clearly marked stale/unavailable, with source and a timestamp in
America/Los_Angeles (`PT (America/Los_Angeles)`).

Env: `HERMES_PRICES_URL` (default `http://127.0.0.1:57053`). `scripts/telegram_bot.sh` passes it
and starts IMPER with `HERMES_PRICES_ADDR=127.0.0.1:57053`. Rebuild IMPER after this branch is
merged; the prices listener is new.

## Tests

- Go, recorded fixtures: `cd imper-command && go test -count=1 ./internal/prices/`
- Python formatter + `/price` access: `jana-brain/tests/test_price_feeds.py` (part of pytest)
- Live smoke (network, not in `run_all_tests.sh`): `scripts/price_feeds_smoke.sh`

## Merge plan (do not push)

This branch is `feat/price-feeds`, created from `feat/jana-telegram` at `0299527`. Another worker
owns `/workspace/sovereign-nexus/repo-telegram` on `feat/jana-telegram` — **do not edit that
worktree**. This work stays in `/workspace/sovereign-nexus/repo-prices`.

Suggested merge once the Telegram seller work is committed:

1. Let `feat/jana-telegram` land (or rebase) first so seller roles (`/addseller`, `is_seller`,
   5% split, Mini App) are the base.
2. Rebase `feat/price-feeds` onto the updated `feat/jana-telegram`.
3. Likely touch-points / conflicts (small, deliberate hooks):
   - `jana-brain/src/telegram_bot/core.py` — HELP line, `/price` gate in `handle_text`, dispatch.
   - `jana-brain/src/telegram_bot/ptb_app.py` — `COMMANDS` entry for `price`.
   - `jana-brain/src/telegram_bot/venice.py` — persona command list.
   - `scripts/telegram_bot.sh` — `HERMES_PRICES_ADDR` / `HERMES_PRICES_URL` in the clean env.
   - `imper-command/cmd/main.go` — goroutine starting `prices.New(...).Serve()`.
   - `docs/TELEGRAM_BOT.md`, `README.md`.
4. After rebase, confirm `can_view_prices` still calls `Service.is_seller` if that method exists
   (it already does via duck typing). Point it at whatever seller predicate the other branch
   ships if the name differs. `/price` must not unlock `/send` or `/balance` for sellers.
5. Rebuild IMPER (`go build -o .e2e-bin/imper ./cmd` from `imper-command`).
6. Run `scripts/run_all_tests.sh` in this worktree and expect `ALL GREEN`.
7. Optional live check: `scripts/price_feeds_smoke.sh`.
8. **No push** until Kyleigh says to push, and then to this branch, never `main`.

Most of the implementation is new files (`imper-command/internal/prices/**`,
`jana-brain/src/telegram_bot/prices.py`, `tests/test_price_feeds.py`, `docs/PRICE_FEEDS.md`,
`scripts/price_feeds_smoke.sh`, `imper-command/cmd/pricesfeed`).
