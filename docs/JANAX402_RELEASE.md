# JANAX402 release path

The [public JANAX402 site](https://janax402.onrender.com/) is a static frontend. It links to [the JANA bot](https://t.me/JANAX402_bot) and displays an Arbitrum Sepolia token tracker. The [Telegram Mini App](https://github.com/kyronaextra/jana-app) currently sends UI actions to the bot; it does not call JANUS. The website's demo is not an active checkout.

## Requirements

- Development settlement: **Arbitrum Sepolia (421614), native test USDC**, with a disposable funded test payer and a test merchant address controlled by the operator.
- Production target: **Base (8453)**. Do not enable mainnet on this branch: selecting Base requires adding and testing an explicit chain and token configuration. The current JANUS chain settings are not a Base configuration.
- Engine: dedicated Linux host or VPS. Keep internal gRPC interfaces private; use an HTTPS boundary for website requests.
- Internal wire: strict W4Roman Protobuf over gRPC. No CBOR migration.
- x402JANA is the project token, not the native USDC currently accepted by JANUS. Do not put a Base token address on the site until its deployment and ownership are verified. Specify supply, initial recipient, and admin permissions before preparing any mainnet deployment.

## Verify JANA locally from Git Bash

Use Python 3.10+ in an active virtual environment from the repository root:

```bash
python -m pip install --upgrade 'protobuf>=7.35.1,<8' 'grpcio>=1.86.0'
bash scripts/jana-dry-run.sh
```

This checks the actual CLI output and chain and amount fields. It requires no Go, Rust, RPC, wallets, or funded accounts. It is not a payment test. On the Linux host, run the repo's mock end-to-end harness before using any signing key.

## Connect the services

1. Run HERMES and JANUS on the private host and verify the mock request on that host. A mock `not_sent` result is not acceptance for settlement.
2. Add an authenticated HTTPS application backend that owns request IDs, server-priced quotes, and a durable receipt store. Keep it separate from the public static frontend.
3. Connect the web payment flow to the backend. Use x402 v2 at the HTTPS boundary and translate into internal W4Roman. Only release purchase access after an independently verified receipt matches the expected chain, token, payee, and amount. A repeat request must not trigger a second transfer.
4. Connect the existing Telegram bot worker to authorized status and receipt lookup. Keep the bot token and any webhook secret in the worker's secret settings. Validate chat identity server-side and only disclose receipts belonging to that account. If the Mini App calls the backend directly, validate Telegram init data server-side. Don't switch an existing poller to a webhook without identifying its deployment first. For digital goods sold inside Telegram, use Telegram Stars, not a crypto checkout inside the bot or Mini App.
5. Run one operator-approved testnet payment end-to-end. Acceptance: successful receipt, a transaction hash inspectable on Arbitrum Sepolia, the same status in the website and Telegram, and no double charge when retried. Keep Base mainnet disabled until this passes.

References: [x402 v2](https://github.com/x402-foundation/x402/blob/main/specs/x402-specification-v2.md), [Telegram Mini App data validation](https://core.telegram.org/bots/webapps#validating-data-received-via-the-mini-app), [Telegram Stars](https://core.telegram.org/bots/payments-stars).
