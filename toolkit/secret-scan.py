#!/usr/bin/env python3
"""secret-scan.py — pre-push guard (RULESET II made automatic).
Scans the push range for secret-shaped content. Exit 1 = BLOCK THE PUSH."""
import re, subprocess, sys
PATTERNS = [
    (r"(sk|pk)-[A-Za-z0-9_\-]{20,}", "API key prefix"),
    (r"alch_[A-Za-z0-9_\-]{20,}", "Alchemy key"),
    (r"gh[pousr]_[A-Za-z0-9]{30,}", "GitHub token"),
    (r"0x[0-9a-fA-F]{64}\b(?!.*\b(?:test|TEST|deadbeef|0000)\b)", "possible private key (64 hex)"),
    (r"(TELEGRAM_BOT_TOKEN|VENICE_API_KEY|OPENAI_API_KEY|SECRET_KEY|PRIVATE_KEY)\s*=\s*\S+", "live env assignment"),
    (r"BEGIN (RSA|EC|OPENSSH|PGP) PRIVATE KEY", "PEM key"),
    (r"xox[baprs]-", "Slack token"),
]
ALLOWED = [
    (r'var ZERO = "0x0{40}"', "public burn-address constant (zero address)"),
    (r'0x1{64}', "dev test key dummy (all ones, unfunded)"),
    (r'deadbeef', "dev test nonce constant"),
    (r'0xddf252ad1be2c89b69c2b068fc378daa952ba7f163c4a11628f55a4df523b3ef', "public ERC-20 Transfer event hash"),
]

def main():
    diff = subprocess.run(["git", "log", "-p", "--all", "--since=last 15 minutes", ],
                          capture_output=True, text=True).stdout
    staged = subprocess.run(["git", "diff", "--cached", "-p"], capture_output=True, text=True).stdout
    blob = diff + "\n" + staged
    hits = []
    for pattern, label in PATTERNS:
        for m in re.finditer(pattern, blob):
            line = [l for l in blob[:m.end()].splitlines() if pattern.replace("\\b","") and re.search(pattern.replace("\\b",""), l)] 
            full = line[-1] if line else blob[max(0, m.start()-100):m.end()+100]
            hits.append(f"{label}: …{full[:160]}")
    hits = [h for h in hits if not any(re.search(al, h) for al, _ in ALLOWED)]
    if hits:
        print("⛔ SECRET-SCAN BLOCKED THE PUSH:")
        for h in sorted(set(hits)):
            print("  ⚠", h)
        print("Rule II (secrets law): no keys in git. If these are test constants,")
        print("whitelist them explicitly in toolkit/secret-scan.py ALLOW list and document.")
        return 1
    print("secret-scan: clean ✓")
    return 0
if __name__ == "__main__":
    sys.exit(main())
