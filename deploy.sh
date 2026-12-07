#!/usr/bin/env bash
# Plan an immutable verify-only deployment. This command never writes to the remote.
set -euo pipefail
if [[ $# != 1 || "$1" != sovereign-main ]]; then
    echo 'Usage: bash deploy.sh sovereign-main' >&2
    exit 2
fi
cd -- "$(dirname -- "${BASH_SOURCE[0]}")"
line=$(git ls-remote --exit-code origin refs/heads/sovereign-main)
read -r revision ref <<< "$line"
[[ "$ref" == refs/heads/sovereign-main && "$revision" =~ ^[0-9a-f]{40}$ ]] ||
    { echo 'Cannot verify the origin/sovereign-main revision.' >&2; exit 1; }
printf 'Verify-only deployment plan: %s\nNo push, SSH, or deployment was performed.\n' "$revision"
printf '%s\n' 'On the dedicated test VPS, from an existing Sovereign Nexus clone:'
printf 'git fetch origin sovereign-main\n'
printf 'git worktree add --detach "$HOME/sovereign-test-%s" %s\n' "${revision:0:12}" "$revision"
printf 'cd "$HOME/sovereign-test-%s" && bash scripts/nexus-verify.sh up\n' "${revision:0:12}"
printf '%s\n' 'Then run a local smoke test and inspect service logs before reporting success.'
