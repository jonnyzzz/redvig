#!/bin/sh
# Golden test: the rendered scripts must equal the committed goldens byte for byte.
# The goldens are committed alongside the templates; a template or module-table
# change must regenerate them (a reviewed diff, not an accidental one).
#
# Args (any order): the two rendered scripts ($1, $2) + the two committed goldens.
set -eu

. "$(dirname -- "$0")/resolve_arg.sh"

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
