#!/bin/sh
# sh -n on the rendered install.sh, on every OS.
# Args: the two rendered scripts; the script finds install.sh among them.
set -eu

for arg in "$@"; do
  if [ "$(basename "$arg")" = "install.sh" ]; then
    sh -n "$arg"
    echo "OK: install.sh parses (sh -n)"
    exit 0
  fi
done
echo "FAIL: install.sh not found in args: $*" >&2
exit 1
