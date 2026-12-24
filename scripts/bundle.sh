#!/usr/bin/env bash
# Build Rebar.app into target/Rebar.app.
#   scripts/bundle.sh            build the bundle
#   scripts/bundle.sh --install  ...and copy it to ~/Applications, with `rebar` in ~/.local/bin
set -euo pipefail
cd "$(dirname "$0")/.."

version=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
cargo build --release --locked --bins

app=target/Rebar.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS"
cp target/release/rebar "$app/Contents/MacOS/rebar"
sed "s|<string>0\.1\.0</string>|<string>$version</string>|" config/Info.plist > "$app/Contents/Info.plist"

# macOS ties the Location and Bluetooth permissions to the signature. With a
# certificate they survive rebuilds; ad hoc, every rebuild has to be allowed again. A self-signed
# one is enough. REBAR_SIGN_IDENTITY picks another ("-" = ad hoc).
sign=-
for id in "${REBAR_SIGN_IDENTITY:-}" "Rebar Code Signing" "Glint Code Signing"; do
  [ "$id" = - ] && break
  if [ -n "$id" ] && security find-identity -p codesigning 2>/dev/null | grep -qF "\"$id\""; then sign=$id; break; fi
done
[ "$sign" = - ] || echo "Signing with \"$sign\". If macOS asks to use the key, choose Always Allow. REBAR_SIGN_IDENTITY=- does without."
codesign --force --identifier app.rebar.Rebar --sign "$sign" "$app" 2>/dev/null
echo "Built $app ($(du -sh "$app" | cut -f1 | tr -d ' '), signed: $([ "$sign" = - ] && echo 'ad hoc' || echo "$sign"))"

if [ "${1:-}" = --install ]; then
  mkdir -p ~/Applications ~/.local/bin
  rm -rf ~/Applications/Rebar.app
  cp -R "$app" ~/Applications/
  ln -sf ~/Applications/Rebar.app/Contents/MacOS/rebar ~/.local/bin/rebar
  echo "Installed ~/Applications/Rebar.app and ~/.local/bin/rebar"
fi
