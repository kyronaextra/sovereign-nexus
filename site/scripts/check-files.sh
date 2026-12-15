#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
for f in \
  public/index.html \
  public/studium/index.html \
  public/constitution/index.html \
  public/founder/index.html \
  public/institutional/index.html \
  public/mythos/index.html \
  public/mythos/civilizational-tragedy/index.html \
  public/mythos/crystallum/index.html \
  public/js/distribution.js \
  public/js/mythos-physics.js \
  public/markets/index.html \
  public/streamers/index.html \
  public/overlay/index.html \
  public/tracker/index.html \
  public/404.html \
  public/health.txt \
  public/favicon.svg \
  public/css/site.css \
  public/css/overlay.css \
  public/js/config.js \
  public/js/site.js \
  public/js/feeds.js \
  public/js/markets.js \
  public/js/overlay.js \
  public/js/streamers.js \
  public/js/tracker.js \
  render.yaml
do
  test -f "$f"
done
echo "static files ok"
