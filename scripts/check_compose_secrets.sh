#!/usr/bin/env bash
# Static guard: only the janus service may receive the signer key / RPC URL, and no service may use env_file
# (which would hand the whole .env, signer key included, to every container).
set -euo pipefail
F="${1:-$(dirname "$0")/../docker-compose.yml}"
python3 - "$F" <<'PY'
import re, sys
text = open(sys.argv[1]).read()
bad = 0
if re.search(r"^\s*env_file\s*:", text, re.M):
    print("FAIL: env_file found in docker-compose.yml (hands the whole .env to a container)"); bad = 1
svc, cur = {}, None
for line in text.splitlines():
    m = re.match(r"^  ([a-z0-9_-]+):\s*$", line)
    if m: cur = m.group(1); svc[cur] = ""; continue
    if cur: svc[cur] += line + "\n"
for name, body in svc.items():
    code = "\n".join(l for l in body.splitlines() if not l.strip().startswith("#"))
    for key in ("JANUS_SIGNER_PRIVATE_KEY", "ARB_SEPOLIA_RPC_URL", "TELEGRAM_BOT_TOKEN", "VENICE_API_KEY"):
        if key in code and name != "janus":
            print(f"FAIL: service '{name}' is given {key}"); bad = 1
if "janus" not in svc: print("FAIL: no janus service parsed"); bad = 1
print("check_compose_secrets: " + ("FAILED" if bad else "OK (only janus holds signer key + RPC URL, no env_file)"))
sys.exit(bad)
PY
