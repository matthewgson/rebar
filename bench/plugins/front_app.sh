#!/usr/bin/env bash
[ "$SENDER" = front_app_switched ] && "$BAR_NAME" --set "$NAME" label="$INFO"
