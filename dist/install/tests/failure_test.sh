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

# The checksum case tampered the manifest; the later cases install for real.
unset TAMPER_SHA
render_fixtures

# -- concurrent installers: two installs at once, same name, both exit 0 --
conc_home="$(mktemp -d /tmp/redvig-failure-concurrency.XXXXXX)"
trap 'teardown; rm -rf "$HOME_DIR" "$unsup_home" "$conc_home" "${fake_home:-}"' EXIT
HOME="$conc_home" "$WORK_DIR/install.sh" < /dev/null > "$WORK_DIR/conc-1.log" 2>&1 &
pid1=$!
HOME="$conc_home" "$WORK_DIR/install.sh" < /dev/null > "$WORK_DIR/conc-2.log" 2>&1 &
pid2=$!
fail1=0; fail2=0
wait "$pid1" || fail1=$?
wait "$pid2" || fail2=$?
[ "$fail1" = 0 ] || { echo "FAIL: first concurrent installer failed (exit $fail1):\n$(cat "$WORK_DIR/conc-1.log")" >&2; exit 1; }
[ "$fail2" = 0 ] || { echo "FAIL: second concurrent installer failed (exit $fail2):\n$(cat "$WORK_DIR/conc-2.log")" >&2; exit 1; }
module_dirs=$(find "$conc_home/.redvig/binaries" -maxdepth 1 -type d -name 'redvig-*' 2>/dev/null | wc -l | tr -d ' ')
[ "$module_dirs" = 1 ] || { echo "FAIL: expected one module dir after concurrent installs, found: $module_dirs" >&2; exit 1; }

# -- failing fake core: the handoff fails, the launcher stays absent --
fake_home="$(mktemp -d /tmp/redvig-failure-fake-core.XXXXXX)"
trap 'teardown; rm -rf "$HOME_DIR" "$unsup_home" "$conc_home" "${fake_home:-}"' EXIT
fake_stage="$WORK_DIR/fake-stage"
mkdir -p "$fake_stage"
printf '#!/bin/sh\nexit 42\n' > "$fake_stage/redvig"
chmod 0755 "$fake_stage/redvig"
fixture="$WORK_DIR/fixtures/redvig-$version-$PLATFORM.tar.gz"
if tar --version 2>&1 | grep -q 'bsdtar'; then
  tar -czf "$fixture" -C "$fake_stage" --no-xattrs --no-mac-metadata redvig
else
  tar -czf "$fixture" -C "$fake_stage" redvig
fi
export FIXTURE_SHA="$(sha_of "$fixture")"
export FIXTURE_SIZE="$(wc -c < "$fixture" | tr -d ' ')"
render_fixtures
if HOME="$fake_home" "$WORK_DIR/install.sh" < /dev/null > "$WORK_DIR/fake.log" 2>&1; then
  echo "FAIL: install with a failing core must not exit 0" >&2
  exit 1
fi
grep -q "install redvig" "$WORK_DIR/fake.log" \
  || { echo "FAIL: expected a handoff failure in the log:\n$(cat "$WORK_DIR/fake.log")" >&2; exit 1; }
[ ! -e "$fake_home/.redvig/bin/redvig" ] \
  || { echo "FAIL: launcher must not exist after a failing core" >&2; exit 1; }

echo "OK: failure cases passed (bad checksum + unsupported platform + concurrent installers + failing fake core)"
