# Sovereign Nexus — Symmetry Stress Test Report (for the Tribal Council)

> Template. Copy to `reports/YYYY-MM-DD-<run>.md` and fill in. The scripts write raw per-case tables
> to `test-suite/reports/<suite>-mock.md` (and `-mock+real-rpc.md` when `ARB_SEPOLIA_RPC_URL` is set).
> Never paste private keys, RPC URLs with embedded API keys, or personal data into this report.

## 1. Run identity

| Field | Value |
|---|---|
| Date / time (with zone) | |
| Operator | |
| Repo version / commit | |
| JANUS build (`cargo --version`, profile) | |
| Chain mode | mock only / mock + real Arbitrum Sepolia (read-only) |
| RPC provider (name only, no URL/key) | |
| Payer address used for real-mode reads (public address) | |
| settlement_enabled | false (must be false for stress runs) |

## 2. KPI summary (brief §4)

| KPI | Target | Result | Evidence |
|---|---|---|---|
| Zero-Trust Validation: transactions passing Symmetry Check in JANUS before settlement | 100% | | `cargo test` + scripts |
| Symmetry Recovery: Lying Gateway cases rejected | all | __ / __ | `lying_gateway-*.md` |
| Symmetry Recovery: Mush Injection cases rejected | all | __ / __ | `mush_injection-*.md` |
| Ghost Balance cases rejected | all | __ / __ | `ghost_balance-*.md` |
| Transactions sent during the run | 0 | | every receipt `tx_hash = null` |
| Identity Shielding (IMPER routing PII leak) | 0 | not measured by these scripts | |
| Settlement latency | machine-time | not measured (nothing settles) | |

## 3. Per-suite results

### 3.1 lying_gateway_test.sh
PASS __ / FAIL __ / SKIP __. Failures (case, expected, got, notes):

### 3.2 mush_injection_test.sh
PASS __ / FAIL __ / SKIP __. Failures:

### 3.3 ghost_balance_test.sh
PASS __ / FAIL __ / SKIP __. Failures:

### 3.4 Unit tests
| Tier | Command | Passed | Failed |
|---|---|---|---|
| JANUS (Rust) | `cd janus-vault && cargo test` | | |
| IMPER/HERMES (Go) | `cd imper-command && go test ./...` | | |
| JANA (Python) | `cd jana-brain && pytest -q` | | |

## 4. Findings

| # | Severity | Finding | Reproduction (case name) | Action |
|---|---|---|---|---|

## 5. Sign-off

- [ ] No transaction was sent (no tx hash in any receipt).
- [ ] No private key was used, printed, or stored.
- [ ] Every rejection carried a typed `RejectionReason`.
- Reviewed by: ______  Date: ______
