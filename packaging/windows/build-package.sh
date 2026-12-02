#!/usr/bin/env bash
# Builds JANA-Nexus-windows.zip on Linux: cross-compiles the Go gateway and the Rust vault for Windows x64,
# assembles the Python brain + scripts + configs, zips, and verifies that no secret ended up in the zip.
#
# Toolchain (all user-space, no root):
#   * Go:   GOOS=windows GOARCH=amd64 CGO_ENABLED=0
#   * Rust: rustup target x86_64-pc-windows-gnu + llvm-mingw (clang/lld + mingw-w64 sysroot). llvm-mingw has no
#           libgcc, so two empty archives satisfy rustc's `-lgcc -lgcc_eh`, and libunwind.a is linked statically.
# Env (defaults match the Grok Bot box):
#   LLVM_MINGW=<dir of llvm-mingw>   OUT=<output dir>   TOOLS_ENV=<file that puts cargo/go on PATH>
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
HERE="$ROOT/packaging/windows"
OUT="${OUT:-/workspace/jana-windows}"
LLVM_MINGW="${LLVM_MINGW:-$(ls -d "$OUT"/llvm-mingw-*/ 2>/dev/null | head -1)}"; LLVM_MINGW="${LLVM_MINGW%/}"
[ -n "$LLVM_MINGW" ] && [ -x "$LLVM_MINGW/bin/x86_64-w64-mingw32-gcc" ] || { echo "set LLVM_MINGW to an extracted llvm-mingw (github.com/mstorsjo/llvm-mingw)"; exit 1; }
[ -n "${TOOLS_ENV:-}" ] && source "$TOOLS_ENV"
STAGE="$OUT/stage/JANA-Nexus-windows"; ZIP="$OUT/JANA-Nexus-windows.zip"
rm -rf "$STAGE" "$ZIP"; mkdir -p "$STAGE"/{bin,config,docs,jana-brain,shared-proto/generated,scripts}

echo "== Go (hermes.exe)"
(cd "$ROOT/imper-command" && CGO_ENABLED=0 GOOS=windows GOARCH=amd64 go build -trimpath -ldflags "-s -w" -o "$STAGE/bin/hermes.exe" ./cmd)

echo "== Rust (janus-vault.exe)"
mkdir -p "$OUT/gccstub"; (cd "$OUT/gccstub" && "$LLVM_MINGW/bin/llvm-ar" rcs libgcc.a && "$LLVM_MINGW/bin/llvm-ar" rcs libgcc_eh.a)
(cd "$ROOT/janus-vault" && PATH="$LLVM_MINGW/bin:$PATH" \
  CARGO_TARGET_DIR="$OUT/rust-target" CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc \
  CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS="-L native=$OUT/gccstub -C link-arg=$LLVM_MINGW/x86_64-w64-mingw32/lib/libunwind.a" \
  cargo build --release --target x86_64-pc-windows-gnu --locked)
"$LLVM_MINGW/bin/x86_64-w64-mingw32-strip" -o "$STAGE/bin/janus-vault.exe" "$OUT/rust-target/x86_64-pc-windows-gnu/release/janus-vault.exe"

echo "== assemble"
cp "$ROOT/imper-command/config/hermes.telegram.json" "$STAGE/config/hermes.json"
cp "$ROOT/janus-vault/config/janus-telegram.toml"    "$STAGE/config/janus.toml"
cp -r "$ROOT/jana-brain/src" "$STAGE/jana-brain/"
cp -r "$ROOT/shared-proto/generated/python" "$STAGE/shared-proto/generated/"
find "$STAGE" -name __pycache__ -type d -prune -exec rm -rf {} +
find "$STAGE" -name '*.pyc' -delete
cp "$ROOT"/docs/{TELEGRAM_BOT,PRICE_FEEDS,OPERATIONS}.md "$STAGE/docs/"
cd "$HERE"
cp README-WINDOWS.md .env.example requirements-windows.txt setup.ps1 start.ps1 stop.ps1 status.ps1 setup.cmd start.cmd stop.cmd status.cmd "$STAGE/"
cp scripts/_common.ps1 "$STAGE/scripts/"
{ echo "JANA / Sovereign Nexus Windows package"; echo "source: branch $(git -C "$ROOT" rev-parse --abbrev-ref HEAD) @ $(git -C "$ROOT" rev-parse --short HEAD)"; echo "built: $(date -u +%FT%TZ) (UTC)";
  echo "settlement: OFF (forced). testnet only. No secrets in this package."; } > "$STAGE/BUILD-INFO.txt"
( cd "$STAGE" && find . -type f ! -name SHA256SUMS | sort | xargs sha256sum > SHA256SUMS )
# Windows tools like CRLF; keep PowerShell/cmd/md/txt files CRLF (the .cmd files already are).
for f in "$STAGE"/*.ps1 "$STAGE"/scripts/*.ps1 "$STAGE"/README-WINDOWS.md "$STAGE"/.env.example "$STAGE"/BUILD-INFO.txt "$STAGE"/requirements-windows.txt; do sed -i 's/\r$//; s/$/\r/' "$f"; done
( cd "$STAGE" && find . -type f ! -name SHA256SUMS | sort | xargs sha256sum > SHA256SUMS )

echo "== zip + secret scan"
( cd "$OUT/stage" && python3 - "$ZIP" <<'PY'
import sys, zipfile, os
z = zipfile.ZipFile(sys.argv[1], "w", zipfile.ZIP_DEFLATED, compresslevel=9)
for d, _, fs in os.walk("JANA-Nexus-windows"):
    for f in sorted(fs):
        p = os.path.join(d, f); z.write(p, p)
z.close()
PY
)
"$HERE/verify-no-secrets.sh" "$ZIP"
ls -la "$ZIP"
