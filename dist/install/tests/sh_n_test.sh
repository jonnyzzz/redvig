#!/bin/sh
# sh -n on the rendered install.sh, on every OS.
# Args: the two rendered scripts; the script finds install.sh among them.
set -eu

. "$(dirname -- "$0")/resolve_arg.sh"

for arg in "$@"; do
  if [ "$(basename -- "$arg")" = "install.sh" ]; then
    resolved=$(resolve_arg "$arg")
    sh -n "$resolved"
    echo "OK: install.sh parses (sh -n)"
    exit 0
  fi
done
echo "FAIL: install.sh not found in args: $*" >&2
exit 1
