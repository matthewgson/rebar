#!/usr/bin/env bash
# Does starting Rebar take the focus from the app in use? Starts a hidden copy and prints every
# change of the active app meanwhile. Good: one line.
set -euo pipefail
cd "$(dirname "$0")/.."
dir=$(mktemp -d); export REBAR_DIR=$dir REBAR_GHOST=1
trap 'kill $pid 2>/dev/null || true; rm -rf "$dir"' EXIT
last=
target/release/rebar daemon & pid=$!
for _ in $(seq 60); do
  now=$(lsappinfo info -only name,pid "$(lsappinfo front)" | tr -d '"' | tr '\n' ' ')
  [ "$now" = "$last" ] || echo "active: $now"
  last=$now; sleep 0.05
done
target/release/rebar status | grep -c '^bar' | sed 's/$/ bars shown/'
