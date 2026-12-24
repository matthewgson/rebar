#!/usr/bin/env bash
"$BAR_NAME" --set "$NAME" label="$(ipconfig getifaddr en0 >/dev/null && echo on || echo off)"
