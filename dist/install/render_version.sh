#!/bin/sh
# usage: render_version.sh <input> <output> release|dev
# Writes the render version (specs/cli/rust.md) without a trailing newline:
# the release version as committed, or <major>-dev from cli/VERSION.
set -eu
value=$(tr -d '\r\n' < "$1")
if [ "$3" = dev ]; then
  value="$value-dev"
fi
printf '%s' "$value" > "$2"
