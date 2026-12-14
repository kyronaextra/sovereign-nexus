#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
sh scripts/check-files.sh
if command -v node >/dev/null 2>&1; then
  node --check public/js/config.js
  node --check public/js/site.js
  node --check public/js/feeds.js
  node --check public/js/markets.js
  node --check public/js/overlay.js
  node --check public/js/streamers.js
  node --check public/js/tracker.js
  node --check public/js/mythos-physics.js
  node scripts/check-logic.js
else
  echo "node not found; skipped logic checks"
fi
