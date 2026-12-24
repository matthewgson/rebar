#!/usr/bin/env bash
# Pictures of Rebar without disturbing anyone: its windows are put below the desktop picture, where
# they ignore the mouse and cannot take the keyboard. Runs next to the real one, with made-up data.
#   scripts/ghost.sh DIR            the bar of each screen, and every menu, as PNG files in DIR
#   scripts/ghost.sh DIR live       the same with real data
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:?where to put the pictures}; mkdir -p "$out"
dir=$(mktemp -d); export REBAR_DIR=$dir REBAR_GHOST=1
[ "${2:-}" = live ] || export REBAR_DEMO=1
bin=${REBAR_BIN:-target/release/rebar}
"$bin" daemon & pid=$!
trap 'kill $pid 2>/dev/null || true; rm -rf "$dir"' EXIT
for _ in $(seq 50); do "$bin" status >/dev/null 2>&1 && break; sleep 0.1; done
sleep "${WARM:-0.5}"
id() { "$bin" status | sed -n "s/^$1: .*window \([0-9]*\).*/\1/p"; }
n=0; for w in $(id bar); do n=$((n + 1)); screencapture -x -o -l"$w" "$out/bar$n.png"; done
for m in ${MENUS:-apple wifi bluetooth sound battery clock cpu ram net input vpn}; do
  "$bin" menu "$m" || continue
  sleep "${WAIT:-0.25}"
  screencapture -x -o -l"$(id menu)" "$out/$m.png"
  "$bin" menu
done
"$bin" status > "$out/status.txt"
