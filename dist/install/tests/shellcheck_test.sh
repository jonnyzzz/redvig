#!/bin/sh
# shellcheck on the rendered install.sh (CI-only; excluded by the default tag
# filter). Fails loudly when shellcheck is missing — CI must install it.
#
# Args: the rendered scripts (install.sh among them).
set -eu

sh_path=
for arg in "$@"; do
  if [ "$(basename "$arg")" = "install.sh" ]; then
    sh_path="$arg"
    break
  fi
done
[ -n "$sh_path" ] || { echo "FAIL: install.sh not found in args: $*" >&2; exit 1; }

if ! command -v shellcheck >/dev/null 2>&1; then
  echo "ERROR: shellcheck not on PATH — CI must install shellcheck (it is preinstalled on ubuntu-24.04 runners)" >&2
  exit 1
fi

shellcheck --severity=warning "$sh_path"
echo "OK: shellcheck (install.sh)"
