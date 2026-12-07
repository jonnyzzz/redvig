#!/bin/sh
# Golden test: the rendered scripts must equal the committed goldens byte for byte.
# The goldens are committed alongside the templates; a template or module-table
# change must regenerate them (a reviewed diff, not an accidental one).
#
# Args (any order): the two rendered scripts ($1, $2) + the two committed goldens.
set -eu

rendered_sh=
rendered_ps=
expected_sh=
expected_ps=
for arg in "$@"; do
  case "$(basename "$arg")" in
    install.sh)
      case "$arg" in
        */testdata/*) expected_sh="$arg" ;;
        *) rendered_sh="$arg" ;;
      esac
      ;;
    install.ps1)
      case "$arg" in
        */testdata/*) expected_ps="$arg" ;;
        *) rendered_ps="$arg" ;;
      esac
      ;;
  esac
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
