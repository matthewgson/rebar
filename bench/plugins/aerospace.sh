#!/usr/bin/env bash
if [ "$1" = "$FOCUSED_WORKSPACE" ]; then
  "$BAR_NAME" --set "$NAME" background.drawing=on
else
  "$BAR_NAME" --set "$NAME" background.drawing=off
fi
