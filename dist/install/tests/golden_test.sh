#!/bin/sh
# Golden test: the rendered scripts must equal the committed goldens byte for byte.
# The goldens are committed alongside the templates; a template or module-table
# change must regenerate them (a reviewed diff, not an accidental one).
#
# Args (any order): the two rendered scripts ($1, $2) + the two committed goldens.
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

rendered_sh=
rendered_ps=
expected_sh=
expected_ps=
for arg in "$@"; do
  name=$(basename -- "$arg")
  case "$name" in
    install.sh|install.ps1) ;;
    *) continue ;;
  esac
  # The identity (rendered vs committed golden) comes from the raw arg, which
  # is always package-relative (dist/install/...); the resolved path is only
  # for reading the file.
  is_golden=0
  case "$arg" in
    */testdata/*) is_golden=1 ;;
  esac
  resolved=$(resolve_arg "$arg")
  if [ "$is_golden" = 1 ]; then
    case "$name" in
      install.sh) expected_sh="$resolved" ;;
      install.ps1) expected_ps="$resolved" ;;
    esac
  else
    case "$name" in
      install.sh) rendered_sh="$resolved" ;;
      install.ps1) rendered_ps="$resolved" ;;
    esac
  fi
done

for v in rendered_sh rendered_ps expected_sh expected_ps; do
  eval "x=\$$v"
  [ -n "$x" ] || { echo "FAIL: missing arg '$v'" >&2; exit 1; }
done

if ! diff -u "$expected_sh" "$rendered_sh"; then
  echo "FAIL: rendered install.sh differs from the committed golden" >&2
  exit 1
fi
if ! diff -u "$expected_ps" "$rendered_ps"; then
  echo "FAIL: rendered install.ps1 differs from the committed golden" >&2
  exit 1
fi
echo "OK: both scripts match the committed goldens"
