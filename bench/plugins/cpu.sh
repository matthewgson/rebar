#!/usr/bin/env bash
"$BAR_NAME" --set "$NAME" label="$(ps -A -o %cpu= | awk -v n="$(sysctl -n hw.logicalcpu)" '{s += $1} END {printf "%d%%", s / n}')"
