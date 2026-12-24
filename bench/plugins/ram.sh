#!/usr/bin/env bash
"$BAR_NAME" --set "$NAME" label="$(vm_stat | awk -v total="$(sysctl -n hw.memsize)" '
  /page size of/ {size = $8} /Pages active|wired down|occupied by/ {n += $NF} END {printf "%d%%", n * size / total * 100}')"
