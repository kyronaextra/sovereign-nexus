#!/usr/bin/env bash
# Fails if the zip contains anything shaped like a key/token, an .env file, a sqlite db, or a private-key file.
set -euo pipefail
Z="${1:?zip path}"; T="$(mktemp -d)"; trap 'rm -rf "$T"' EXIT
python3 -c "import zipfile,sys; zipfile.ZipFile(sys.argv[1]).extractall(sys.argv[2])" "$Z" "$T"
bad=0
# 1. file names that must never ship
if find "$T" \( -name '.env' -o -name '*.sqlite*' -o -name '*.pem' -o -name '*.key' -o -name 'bot.env' -o -name 'jana-telegram.env' -o -name 'sovereign-nexus.env' -o -name 'coinbase-balances.json' -o -name '*.pid' -o -name '*.log' \) | grep -q .; then echo "FORBIDDEN FILE NAME:"; find "$T" \( -name '.env' -o -name '*.sqlite*' -o -name '*.pem' -o -name '*.key' -o -name 'bot.env' -o -name 'jana-telegram.env' -o -name 'sovereign-nexus.env' -o -name 'coinbase-balances.json' -o -name '*.pid' -o -name '*.log' \); bad=1; fi
# 2. text files: token / key shapes (binaries are checked separately below). The one allowed 64-hex is the public ERC-20 Transfer event topic.
if grep -rIEn '[0-9]{8,}:[A-Za-z0-9_-]{35}|-----BEGIN [A-Z ]*PRIVATE KEY|(^|[^0-9a-fA-F])(0x)?[0-9a-fA-F]{64}([^0-9a-fA-F]|$)|sk-[A-Za-z0-9]{20,}|VENICE_API_KEY=[A-Za-z0-9_-]{8,}|TELEGRAM_BOT_TOKEN=[0-9]{4,}|PRIVATE_KEY=[A-Za-z0-9_x-]{8,}' "$T" --exclude=SHA256SUMS --exclude='*_pb2*.py' | grep -v 'ddf252ad1be2c89b69c2b068fc378daa952ba7f163c4a11628f55a4df523b3ef'; then echo "SECRET-SHAPED TEXT FOUND"; bad=1; fi
# 3. exact secret values from this machine's environment must not appear anywhere (text or binary); values are never printed
for n in TELEGRAM_BOT_TOKEN TELEGRAM_BOT_TOKEN_NEW TELEGRAM_DEMO_BOT_TOKEN VENICE_API_KEY XAI_API_KEY DEEPSEEK_API_KEY TELEGRAM_API_HASH; do
  v="${!n:-}"; [ ${#v} -ge 8 ] || continue
  if grep -rqF -- "$v" "$T"; then echo "EXACT VALUE OF \$$n FOUND IN ZIP"; bad=1; fi
done
# Optional: SECRETS_DIR=<dir of env files>; every value in them is searched for (in memory only, never printed).
for f in "${SECRETS_DIR:-/nonexistent}"/*; do [ -f "$f" ] || continue
  while IFS= read -r line; do case "$line" in *=*) ;; *) continue;; esac
    case "${line%%=*}" in *KEY*|*TOKEN*|*SECRET*|*PASSWORD*|*PRIVATE*|*HASH*) ;; *) continue;; esac
    v="${line#*=}"; v="${v//\"/}"; v="${v//\'/}"; [ ${#v} -ge 12 ] || continue
    if grep -rqF -- "$v" "$T"; then echo "A VALUE FROM $(basename "$f") FOUND IN ZIP"; bad=1; fi
  done < "$f"
done
[ $bad = 0 ] && echo "verify-no-secrets: CLEAN ($(find "$T" -type f | wc -l) files)" || { echo "verify-no-secrets: FAILED"; exit 1; }
