#!/usr/bin/env bash
# Move between SketchyBar and Rebar. SketchyBar's settings are left alone, so going back is always
# one command.
#
#   scripts/switch.sh rebar        install Rebar, stop SketchyBar, start Rebar, now and at every login
#   scripts/switch.sh sketchybar   the other way round
set -euo pipefail
cd "$(dirname "$0")/.."
rebar=~/Applications/Rebar.app/Contents/MacOS/rebar
label=app.rebar.Rebar
agent=~/Library/LaunchAgents/$label.plist
log=~/Library/Logs/Rebar.log
domain=gui/$(id -u)
# until_ok SECONDS COMMAND...: retry until it succeeds.
until_ok() { local n=$(($1 * 10)); shift; while ! "$@" >/dev/null 2>&1; do n=$((n - 1)); [ $n -gt 0 ] || return 1; sleep 0.1; done; }
gone() { ! "$@"; }
loaded() { launchctl print "$domain/$label"; }

stop_rebar() {
  # The one from Homebrew too, or there would be two bars.
  brew services stop rebar >/dev/null 2>&1 || true
  launchctl bootout "$domain/$label" 2>/dev/null || true
  "$rebar" quit >/dev/null 2>&1 || true
  until_ok 5 gone loaded || { echo "Rebar did not stop."; exit 1; }
  rm -f "$agent"
}

case ${1:-} in
  rebar)
    scripts/bundle.sh --install
    "$rebar" check-config
    stop_rebar
    brew services stop sketchybar >/dev/null 2>&1 || true
    mkdir -p "$(dirname "$agent")"
    cat > "$agent" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>$label</string>
  <key>ProgramArguments</key><array><string>$rebar</string><string>daemon</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
  <key>ProcessType</key><string>Interactive</string>
  <key>StandardErrorPath</key><string>$log</string>
</dict>
</plist>
PLIST
    launchctl bootstrap "$domain" "$agent"
    if ! until_ok 10 "$rebar" status; then
      echo "Rebar did not start (see $log). Starting SketchyBar again."
      stop_rebar
      brew services start sketchybar >/dev/null || true
      exit 1
    fi
    echo "Rebar is running, and will at every login. To go back: scripts/switch.sh sketchybar"
    ;;
  sketchybar)
    stop_rebar
    brew services start sketchybar >/dev/null
    echo "SketchyBar is running."
    ;;
  *) sed -n '2,7s/^# \{0,1\}//p' "$0"; exit 1 ;;
esac
