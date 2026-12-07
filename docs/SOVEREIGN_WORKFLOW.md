# Sovereign Nexus Git Bash workflow

From the repository root on `sovereign-main`:

```bash
source scripts/sovereign-shell.sh
gs
check-jana
```

Use `switch-token`, `switch-ledger`, `switch-preflight`, `switch-main`, or `switch-sovereign`. Switching refuses a dirty tree; updates are fast-forward only. Sourcing the file is a per-shell action. It does not edit your home startup files. To load it automatically, add `source` with the absolute path to this script to your Git Bash startup file.

## Testnet-only Docker

Create `~/.config/sovereign-nexus/testnet.env` on the workstation or dedicated test VPS. Use the repo's `.env.example` as a template, with testnet-only values and **no signing keys**. Use restrictive file permissions on Linux. Secrets are not copied into the repo, and there is no mainnet switch. Avoid running a second stack on the same host ports.

```bash
nexus-up
nexus-logs
nexus-down
```

The verification override forces JANUS settlement off and blanks its signer key. This is not a production profile. Docker startup alone is not evidence of payment or bridge delivery. `check-rpc` requires the bridge proof checkout from PR #14; that branch was not part of this merge.

## Deploy the verify-only stack to a test VPS

One-time prerequisites: provision a dedicated Linux VPS or dedicated test host. Set up a trusted, non-root SSH alias with the verified host key in known_hosts. On that account, keep a read-only GitHub clone at `~/sovereign-nexus`, have Git, Docker Compose v2, Python 3 and flock available, and create `~/.config/sovereign-nexus/testnet.env` without signing keys. Do not run another stack on the same host ports.

```bash
export NEXUS_VPS_HOST=your-configured-ssh-alias
bash deploy.sh sovereign-main --apply
```

Without `--apply`, the command only shows the pinned revision. With it, SSH deploys the published commit into a separate worktree without changing the VPS clone's active branch. The deployment validates the no-signer Compose config, builds the images, runs a JANA dry run, and checks the three loopback listeners. It fails on branch drift and attempts to restore the prior verified revision if the new stack fails to start. This is an engine smoke test, not a live payment or cross-chain proof. The remote stack uses its own Compose project, `sovereign-nexus-remote-verify`.

## Base mainnet readiness

```bash
bash deploy.sh --check-mainnet
```

This command reports the current blockers and exits nonzero without opening SSH or using wallets. Production isn't an environment-file switch: JANUS does not yet support the Base mainnet settlement lane. Implement and independently verify its chain/token policy, production RPC and receipt rules, signer separation and limits, and a testnet settlement/replay proof before enabling any production action. No mainnet execution mode is provided.

References: [Docker Compose run](https://docs.docker.com/reference/cli/docker/compose/run/) and [Docker Compose up](https://docs.docker.com/reference/cli/docker/compose/up/).
