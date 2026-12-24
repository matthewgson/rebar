#!/usr/bin/env bash
"$BAR_NAME" --set "$NAME" label="$(pmset -g batt | grep -Eo '\d+%')"
