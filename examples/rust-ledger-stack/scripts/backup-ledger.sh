#!/usr/bin/env bash
set -euo pipefail
cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
umask 077

backup_dir=${LEDGER_BACKUP_DIR:-backups}
mkdir -p -- "$backup_dir"
temp=$(mktemp "$backup_dir/.ledger-$(date -u +%Y%m%dT%H%M%SZ).XXXXXX")
trap 'rm -f -- "$temp"' EXIT

docker compose exec -T db sh -ec 'pg_dump -Fc -U "$POSTGRES_USER" -d "$POSTGRES_DB"' > "$temp"
test -s "$temp"
final="$backup_dir/${temp##*/.}.dump"
mv -- "$temp" "$final"
printf 'Backup complete: %s\n' "$final"
