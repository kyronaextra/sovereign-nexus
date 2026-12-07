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

## VPS handoff

```bash
bash deploy.sh sovereign-main
```

This prints a detached-worktree plan for the exact published revision. It does not push, SSH, or restart a service. Run the printed steps only from the intended test VPS with the private testnet env already in place. Confirm that the expected loopback services start and run the mock checks before opening any service to traffic. Production routing and Base mainnet are not enabled by this workflow.
