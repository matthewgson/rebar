#!/usr/bin/env bash
# Rebar against SketchyBar: processor time with all scripts, memory, and how fast a change of
# workspace shows. All of them run at the same time, out of sight, next to the bar you use.
#   bench/run.sh [SECONDS] [ROUNDS]
# Needs SketchyBar (brew install felixkratz/formulae/sketchybar; it need not be running), the font
# JetBrainsMono Nerd Font, and Screen Recording permission for your terminal.
set -euo pipefail
cd "$(dirname "$0")/.."
seconds=${1:-30} rounds=${2:-15}
sketchy=$(brew --prefix sketchybar)
pgrep -x sketchybar >/dev/null && { echo "Stop SketchyBar first: brew services stop sketchybar"; exit 1; }
cargo build -q --release --bins --examples
work=$(mktemp -d /private/tmp/rebar-bench.XXXX) # Not /tmp, a link: processes are found by this path.
# The bars are put above the top edge of the screen.
export BENCH_Y=-60 BENCH_BAR=benchbar PATH=$work:$PATH
cleanup() {
  exec 3>&- || true
  [ -z "${bench:-}" ] || kill "$bench" 2>/dev/null || true
  REBAR_DIR=$work target/release/rebar quit >/dev/null 2>&1 || true
  pkill -f "^$work/" || true
  sleep 0.5
  rm -rf "$work"
}
trap cleanup EXIT

# app NAME PROGRAM: opened as apps, so that macOS counts each with its scripts, and in the
# background, so that none of them takes the keyboard.
app() {
  mkdir -p "$work/$1.app/Contents/MacOS"
  cp "$2" "$work/$1.app/Contents/MacOS/$1"
  printf '<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>bench.%s</string><key>CFBundleExecutable</key><string>%s</string><key>LSUIElement</key><true/></dict></plist>' "$1" "$1" > "$work/$1.app/Contents/Info.plist"
  codesign --force -s - "$work/$1.app" 2>/dev/null
}
# start NAME OPTIONS... [--args ARGUMENTS...]
start() { local n=$1; shift; open -g -n -a "$work/$n.app" --env "PATH=$PATH" --env "TMPDIR=$work" --env "BENCH_Y=$BENCH_Y" "$@"; }
app benchrebar target/release/rebar
app sketchybar "$sketchy/bin/sketchybar"
app benchbar "$sketchy/bin/sketchybar"
ln -s "$work/benchbar.app/Contents/MacOS/benchbar" "$work/benchbar"
ln -s "$work/sketchybar.app/Contents/MacOS/sketchybar" "$work/sketchybar"
cp -r "$sketchy/share/sketchybar/examples" "$work/stock"
printf '#!/usr/bin/env bash\nsketchybar --bar y_offset=%s\nCONFIG_DIR=%s\n. %s\n' "$BENCH_Y" "$work/stock" "$work/stock/sketchybarrc" > "$work/stockrc"
cp -r bench "$work/same"
# Not read from here: on an external drive, macOS would ask for permission.
cp config/rebar.toml "$work/rebar.toml"
chmod +x "$work/stockrc"

mkfifo "$work/go"
target/release/examples/bench "$seconds" "$rounds" "$work/wm.sock" \
  "Rebar=^$work/benchrebar.app" "SketchyBar, same items=^$work/benchbar.app" "SketchyBar, its example=^$work/sketchybar.app" < "$work/go" &
bench=$!
exec 3> "$work/go"
sleep 0.3
start benchrebar --env REBAR_GHOST=1 --env "REBAR_DIR=$work" --env "REBAR_WM=$work/wm.sock" --env "REBAR_CONFIG=$work/rebar.toml" --args daemon
start benchbar --args --config "$work/same/sketchybarrc"
start sketchybar --args --config "$work/stockrc"
sleep 8 # Past the work of starting.
echo go >&3
wait "$bench"
