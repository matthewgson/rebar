#!/usr/bin/env bash
[ "$SENDER" = volume_change ] && "$BAR_NAME" --set "$NAME" label="$INFO%"
