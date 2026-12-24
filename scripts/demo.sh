#!/usr/bin/env bash
# Record docs/demo.webp: a hidden Rebar with made-up data over a drawn landscape. Nothing of yours is
# in the picture, and your pointer and keyboard are left alone.
#   scripts/demo.sh [OUT.webp]
# Needs webp (brew install webp), and Screen Recording permission for your terminal.
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:-docs/demo.webp}
cargo build -q --release --bins --examples
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/frames"
export REBAR_DIR=$work REBAR_CONFIG=$work/rebar.toml
cp config/rebar.toml "$REBAR_CONFIG"
target/release/examples/film target/release/rebar "$work/frames"

args=() last=
for f in "$work"/frames/*.png; do
  now=$((10#$(basename "$f" .png)))
  [ -z "$last" ] || [ $((now - last)) -ge 15 ] || continue # Browsers slow down anything shorter.
  [ -z "$last" ] || args+=(-d $((now - last)) "$file")
  last=$now file=$f
done
img2webp -loop 0 -min_size -lossy -q "${QUALITY:-82}" -m 4 "${args[@]}" -d 900 "$file" -o "$out"
[ -z "${KEEP:-}" ] || cp "$work"/frames/*.png "$KEEP"/
echo "$(ls "$work/frames" | wc -l | tr -d ' ') frames, $(ls -lh "$out" | awk '{print $5}')"
