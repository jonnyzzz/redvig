#!/bin/sh
# sh -n on the rendered install.sh, on every OS.
# Args: the two rendered scripts; the script finds install.sh among them.
set -eu

_here=$(dirname -- "$0")
_lib=
for _c in "$_here/resolve_arg.sh" \
    "$_here/dist/install/resolve_arg.sh" \
    "./dist/install/resolve_arg.sh" \
    "${RUNFILES_DIR:-}/_main/dist/install/resolve_arg.sh" \
    "${RUNFILES_DIR:-}/dist/install/resolve_arg.sh"; do
  if [ -n "$_c" ] && [ -f "$_c" ]; then _lib="$_c"; break; fi
done
if [ -z "$_lib" ] && [ -n "${RUNFILES_MANIFEST_FILE:-}" ] && [ -f "$RUNFILES_MANIFEST_FILE" ]; then
  _lib=$(awk -v key="_main/dist/install/resolve_arg.sh" 'index($0, key " ") == 1 { print substr($0, length(key) + 2); exit }' "$RUNFILES_MANIFEST_FILE" 2>/dev/null)
fi
if [ -z "$_lib" ] || [ ! -f "$_lib" ]; then
  echo "FAIL: resolve_arg.sh not found" >&2
  exit 1
fi
. "$_lib"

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
