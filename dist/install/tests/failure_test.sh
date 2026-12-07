#!/bin/sh
# Failure cases for the install script.
#
# Usage: failure_test.sh INSTALLGEN REDVIG_BIN VERSION_FILE TEMPLATE_SH TEMPLATE_PS
set -eu

. "$(dirname "$0")/fixture-env.sh"

INSTALLGEN="$1"
REDVIG="$2"
VERSION_FILE="$3"
TEMPLATE_SH="$4"
TEMPLATE_PS="$5"

version=$(tr -d '[:space:]' < "$VERSION_FILE")
[ -n "$version" ] || { echo "error: empty version" >&2; exit 1; }

# -- bad checksum: the baked sha does not match the served archive --
export TAMPER_SHA=1
setup_work "$INSTALLGEN" "$REDVIG" "$version" "$TEMPLATE_SH" "$TEMPLATE_PS"
start_server
render_fixtures
export CURL_CA_BUNDLE="$CA_FILE"

HOME_DIR="$(mktemp -d /tmp/redvig-failure-home.XXXXXX)"
trap 'teardown; rm -rf "$HOME_DIR"' EXIT

# -- bad checksum: the baked sha does not match the served archive --
out="$WORK_DIR/failure.log"
if HOME="$HOME_DIR" "$WORK_DIR/install.sh" < /dev/null > "$out" 2> "$out"; then
  echo "FAIL: install.sh with a wrong sha must exit non-zero" >&2
  exit 1
fi
if [ -d "$HOME_DIR/.redvig/binaries" ] && find "$HOME_DIR/.redvig/binaries" -mindepth 1 -print -quit | grep -q . ; then
  echo "FAIL: nothing should be installed on checksum failure (leftover: $(find "$HOME_DIR/.redvig/binaries" -mindepth 1))" >&2
  exit 1
fi
if grep -q "SHA-256 mismatch" "$out"; then :; else
  echo "FAIL: expected a SHA-256 mismatch in the log:\n$(cat "$out")" >&2
  exit 1
fi
# Staging dirs must be cleaned up.
if [ -d "$HOME_DIR/.redvig/binaries" ] && find "$HOME_DIR/.redvig/binaries" -name '.tmp.*' -print -quit | grep -q . ; then
  echo "FAIL: staging dirs not cleaned up" >&2
  exit 1
fi

# -- unsupported platform: a platform outside the baked table --
# A fresh home: anything under it proves the script installed something.
unsup_home="$(mktemp -d /tmp/redvig-failure-unsup-home.XXXXXX)"
trap 'teardown; rm -rf "$HOME_DIR" "$unsup_home"' EXIT
HOME="$unsup_home" REDVIG_OS=linux REDVIG_CPU=i386 "$WORK_DIR/install.sh" < /dev/null > "$WORK_DIR/unsup.log" 2>&1 || true
grep -q "ERROR: redvig does not support linux/i386" "$WORK_DIR/unsup.log" \
  || { echo "FAIL: unsupported platform did not produce the expected error:\n$(cat "$WORK_DIR/unsup.log")" >&2; exit 1; }
[ -e "$unsup_home/.redvig" ] && { echo "FAIL: unsupported platform installed something" >&2; exit 1; }

echo "OK: failure cases passed (bad checksum + unsupported platform)"
