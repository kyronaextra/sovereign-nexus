#!/usr/bin/env bash
set -euo pipefail
die() { printf '%s\n' "$*" >&2; exit 1; }
sha=${1:-}
[[ "$sha" =~ ^[0-9a-f]{40}$ ]] || die 'Expected a pinned Git commit.'
[[ "$(id -u)" != 0 ]] || die 'Use a non-root deploy account.'
for cmd in git docker flock python3; do
    command -v "$cmd" >/dev/null || die "Missing required command: $cmd."
done
unset DOCKER_HOST DOCKER_CONTEXT
[[ "$(docker context show)" == default ]] || die 'Expected the local default Docker context on the test VPS.'
repo="$HOME/sovereign-nexus"
state="$HOME/.local/state/sovereign-nexus-verify"
env_file="$HOME/.config/sovereign-nexus/testnet.env"
[[ -f "$env_file" ]] || die 'Missing private testnet.env on the VPS.'
origin=$(git -C "$repo" remote get-url origin)
case "$origin" in
    https://github.com/kyronaextra/sovereign-nexus|https://github.com/kyronaextra/sovereign-nexus.git|git@github.com:kyronaextra/sovereign-nexus.git) ;;
    *) die 'The VPS checkout does not use the Sovereign Nexus GitHub origin.' ;;
esac
umask 077
mkdir -p -- "$state/releases"
exec 9>"$state/lock"
flock -n 9 || die 'A verify-only deployment is already running.'
GIT_TERMINAL_PROMPT=0 git -C "$repo" fetch --no-tags origin refs/heads/sovereign-main
[[ "$(git -C "$repo" rev-parse FETCH_HEAD)" == "$sha" ]] ||
    die 'The published branch changed during deployment; rerun to pin the new revision.'
prepare() {
    local release="$state/releases/$1"
    if [[ ! -e "$release" ]]; then
        git -C "$repo" worktree add --detach "$release" "$1" >&2 || return 1
    fi
    [[ -f "$release/.git" && "$(git -C "$release" rev-parse HEAD)" == "$1" &&
        -z "$(git -C "$release" status --porcelain --untracked-files=all)" ]] || return 1
}
compose() {
    local release="$state/releases/$1"
    shift
    NEXUS_COMPOSE_ENV_FILE="$env_file" docker compose --project-name sovereign-nexus-remote-verify \
      --project-directory "$release" --env-file "$env_file" \
      -f "$release/docker-compose.yml" -f "$release/docker-compose.verify.yml" "$@"
}
safe_config() {
    compose "$1" config --format json | python3 -c '
import json, sys
services = json.load(sys.stdin)["services"]
janus = services["janus"]["environment"]
if janus.get("JANUS_SETTLEMENT_ENABLED") != "false" or janus.get("JANUS_SIGNER_PRIVATE_KEY") != "":
    sys.exit("Verify-only signer or settlement override did not apply.")
for service in services.values():
    for port in service.get("ports", []):
        if port.get("host_ip") != "127.0.0.1":
            sys.exit("A published port is not bound to IPv4 loopback.")
'
}
build_and_check_jana() {
    compose "$1" --profile cli build janus imper mockseller jana || return 1
    compose "$1" run --rm --no-deps -T --entrypoint python \
      -e S_CHAIN_ID=421614 \
      -e USDC_CONTRACT_ADDRESS=0x75faf114eafb1BDbe2F0316DF893fd58CE46AA4d \
      -e JANA_PAYER_ADDRESS=0x00000000000000000000000000000000000000aa \
      jana -c 'import main, json, contextlib, io
b = io.StringIO()
with contextlib.redirect_stdout(b):
    code = main.main(["buy traffic data under 0.10 USDC", "--dry-run"])
assert code == 0
out = json.loads(b.getvalue())
d = main.pb.W4RomanDecree.FromString(bytes.fromhex(out["w4roman_hex"]))
assert d.chain_id == 421614 and d.max_price_units == 100000
print("PASS: JANA Arbitrum Sepolia dry run; no transaction sent.")'
}
start_and_check() {
    compose "$1" up --no-build -d --wait --wait-timeout 60 janus imper mockseller || return 1
    python3 - <<'PY'
import socket
import time
for port in (50051, 50052, 8402):
    for attempt in range(10):
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=1):
                break
        except OSError:
            if attempt == 9:
                raise SystemExit(f"Expected service is not reachable on loopback port {port}.")
            time.sleep(1)
print("PASS: HERMES, JANUS and mock seller ports are reachable.")
PY
}
prepare "$sha" || die 'Pinned worktree could not be created or is not clean.'
safe_config "$sha" || die 'Candidate Compose config failed validation.'
previous=
if [[ -f "$state/current" ]]; then
    read -r previous < "$state/current"
    [[ "$previous" =~ ^[0-9a-f]{40}$ ]] && prepare "$previous" && safe_config "$previous" ||
        die 'Previous release is not safe to use as a rollback target.'
else
    existing=$(compose "$sha" ps --all --quiet)
    [[ -z "$existing" ]] || die 'An existing Compose project is not managed by this deployer.'
fi
build_and_check_jana "$sha" || die 'Build or JANA smoke check failed before starting the candidate services.'
if ! start_and_check "$sha"; then
    if [[ -n "$previous" ]]; then
        if build_and_check_jana "$previous" && start_and_check "$previous"; then
            die 'Candidate startup failed; the previous verified revision was restored.'
        fi
        die 'Candidate startup and rollback failed; check the test VPS.'
    fi
    compose "$sha" down || die 'First startup and cleanup failed; check the test VPS.'
    die 'First startup failed; the candidate stack was stopped.'
fi
printf '%s\n' "$sha" > "$state/current.tmp"
mv -- "$state/current.tmp" "$state/current"
printf 'Verify-only deployment passed: %s. Settlement remains off.\n' "$sha"
