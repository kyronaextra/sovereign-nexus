#!/usr/bin/env bash
# Isolated test stack. This entry point cannot enable settlement.
set -euo pipefail
cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
export NEXUS_COMPOSE_ENV_FILE="$HOME/.config/sovereign-nexus/testnet.env"
[[ -f "$NEXUS_COMPOSE_ENV_FILE" ]] ||
    { printf 'Missing private testnet configuration: %s\n' "$NEXUS_COMPOSE_ENV_FILE" >&2; exit 1; }
# The explicit override is required even if the testnet env file contains stale settings.
compose=(docker compose --project-name sovereign-nexus-verify --env-file "$NEXUS_COMPOSE_ENV_FILE"
         -f docker-compose.yml -f docker-compose.verify.yml)
case "${1:-}" in
    up) "${compose[@]}" up --build -d --wait janus imper mockseller ;;
    down) "${compose[@]}" down ;;
    logs) "${compose[@]}" logs --follow ;;
    *) echo 'Usage: nexus-verify.sh {up|down|logs}' >&2; exit 2 ;;
esac
