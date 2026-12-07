# Source from Git Bash: source scripts/sovereign-shell.sh
# Sourcing this file does not fetch, switch, build or deploy anything.
gs() { git status --short --branch "$@"; }
gd() { git diff "$@"; }

nexus-switch() (
    set -e
    case "${1:-}" in
        main) branch=main ;;
        integration) branch=sovereign-main ;;
        token) branch=feat/jana-token ;;
        ledger) branch=add/rust-ledger-stack ;;
        preflight) branch=janax402/release-preflight ;;
        *) printf 'Usage: nexus-switch {main|integration|token|ledger|preflight}\n' >&2; exit 2 ;;
    esac
    root=$(git rev-parse --show-toplevel)
    cd -- "$root"
    [[ -f shared-proto/nexus.proto ]] || { echo 'Open the Sovereign Nexus checkout first.' >&2; exit 1; }
    [[ -z $(git status --porcelain) ]] || { echo 'Commit or stash changes before switching.' >&2; exit 1; }
    git fetch origin "refs/heads/$branch:refs/remotes/origin/$branch"
    if git show-ref --verify --quiet "refs/heads/$branch"; then
        git switch "$branch"
        git merge --ff-only "refs/remotes/origin/$branch"
    else
        git switch --create "$branch" --track "origin/$branch"
    fi
)

switch-token() { nexus-switch token; }
switch-ledger() { nexus-switch ledger; }
switch-preflight() { nexus-switch preflight; }
switch-main() { nexus-switch main; }
switch-sovereign() { nexus-switch integration; }

_nexus_run() (
    set -e
    cd -- "$(git rev-parse --show-toplevel)"
    [[ -f "$1" ]] || { printf '%s is not in this checkout.\n' "$1" >&2; exit 1; }
    "$@"
)

nexus-up() { _nexus_run ./scripts/nexus-verify.sh up; }
nexus-down() { _nexus_run ./scripts/nexus-verify.sh down; }
nexus-logs() { _nexus_run ./scripts/nexus-verify.sh logs; }
check-jana() { _nexus_run ./scripts/jana-dry-run.sh; }
check-rpc() (
    set -e
    cd -- "$(git rev-parse --show-toplevel)"
    [[ -f token/bridge-proof/preflight_testnets.py ]] ||
        { echo 'Bridge RPC check is on janax402/base-ton-proof (PR #14), not this branch.' >&2; exit 1; }
    python token/bridge-proof/preflight_testnets.py --require-private
)

# Plan by default. Pass --apply to execute on NEXUS_VPS_HOST.
nexus-deploy() { _nexus_run ./deploy.sh sovereign-main "$@"; }
nexus-mainnet-check() { _nexus_run ./deploy.sh --check-mainnet; }
