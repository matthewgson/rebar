#!/usr/bin/env bash
state=${TMPDIR:-/tmp}/bench-net
read -r down up <<< "$(netstat -ibn -I en0 | awk 'NR == 2 {print $7, $10}')"
read -r d u < "$state" 2>/dev/null
echo "$down $up" > "$state"
"$BAR_NAME" --set "$NAME" label="$(((down - ${d:-down}) / 2048))K $(((up - ${u:-up}) / 2048))K"
