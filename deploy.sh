#!/usr/bin/env bash
# SSH deploys the verify-only release; it never pushes or switches the VPS clone.
set -euo pipefail
cd -- "$(dirname -- "${BASH_SOURCE[0]}")"
if [[ $# == 1 && "$1" == --check-mainnet ]]; then
    printf '%s\n' 'BLOCKED: Base mainnet settlement is not supported by this release.' \
      'Required: chain ID 8453 and canonical USDC enforced by JANUS; independent RPC and receipt checks;' \
      'separate signing controls, spend limits, and a verified testnet payment and replay check.'
    exit 3
fi
if [[ $# -lt 1 || $# -gt 2 || "$1" != sovereign-main || ( $# == 2 && "$2" != --apply ) ]]; then
    echo 'Usage: bash deploy.sh sovereign-main [--apply] | bash deploy.sh --check-mainnet' >&2
    exit 2
fi
line=$(git ls-remote --exit-code origin refs/heads/sovereign-main)
read -r revision ref <<< "$line"
[[ "$ref" == refs/heads/sovereign-main && "$revision" =~ ^[0-9a-f]{40}$ ]] ||
    { echo 'Cannot verify the origin/sovereign-main revision.' >&2; exit 1; }
if [[ $# == 1 ]]; then
    printf 'Verify-only revision: %s\nTo deploy: set NEXUS_VPS_HOST to your trusted SSH alias, then rerun with --apply.\n' "$revision"
    exit 0
fi
host=${NEXUS_VPS_HOST:-}
[[ "$host" =~ ^[a-zA-Z0-9][a-zA-Z0-9.-]*$ ]] ||
    { echo 'Set NEXUS_VPS_HOST to a non-root SSH host alias (no user, options, or port in the value).' >&2; exit 2; }
ssh -o BatchMode=yes -o StrictHostKeyChecking=yes -o ConnectTimeout=10 -- "$host" \
    "bash -s -- $revision" < scripts/deploy-verify-remote.sh
