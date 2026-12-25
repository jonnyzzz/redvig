#!/bin/sh
# usage: render_version_test.sh <install.sh> <install.ps1> <render_version.txt> <effective_version.txt>
# The rendered scripts carry the render version (specs/cli/rust.md), never the
# core's effective version.
set -eu
render=$(cat "$3")
effective=$(cat "$4")
fail() { echo "FAIL: $*" >&2; exit 1; }
for f in "$1" "$2"; do
  grep -qF -- "$render" "$f" || fail "$f does not carry the render version '$render'"
  # The effective version may be the beginning of the render version.
  if [ "$effective" != "$render" ] && sed "s/$(printf %s "$render" | sed 's/\./\\./g')//g" "$f" | grep -qF -- "$effective"; then
    fail "$f carries the core's effective version '$effective'"
  fi
done
echo "OK: render version '$render' (effective '$effective')"
