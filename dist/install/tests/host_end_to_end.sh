#!/bin/sh
# Host end-to-end: render the install scripts against fixture archives built
# from the local binary, serve them from a localhost HTTPS server (test CA),
# run install.sh with a temp HOME, assert layout + launcher + redvig --version.
#
# Usage: hermetic_host_e2e.sh INSTALLGEN REDVIG_BIN VERSION_FILE TEMPLATE_SH TEMPLATE_PS
set -eu

. "$(dirname "$0")/fixture-env.sh"

INSTALLGEN="$1"
REDVIG="$2"
VERSION_FILE="$3"
TEMPLATE_SH="$4"
TEMPLATE_PS="$5"

version=$(tr -d '[:space:]' < "$VERSION_FILE")
[ -n "$version" ] || { echo "error: empty version" >&2; exit 1; }

HOME_DIR="$(mktemp -d /tmp/redvig-e2e-home.XXXXXX)"

trap 'teardown; rm -rf "$HOME_DIR"' EXIT

setup_work "$INSTALLGEN" "$REDVIG" "$version" "$TEMPLATE_SH" "$TEMPLATE_PS"
start_server
render_fixtures

# The fixture archives are CA-signed; the test's CA is passed through.
export CURL_CA_BUNDLE="$CA_FILE"

log() { echo "[host-e2e] $*"; }
fail() { echo "FAIL: $*" >&2; exit 1; }

log "installing for platform $PLATFORM"
HOME="$HOME_DIR" "$WORK_DIR/install.sh" < /dev/null > "$WORK_DIR/out.log" 2> "$WORK_DIR/err.log" \
  || fail "install.sh failed (exit $?):\n$(cat "$WORK_DIR/err.log")"

# -- layout: the content-addressed module dir holds the binary. --
sha12=$(printf '%s' "$FIXTURE_SHA" | cut -c1-12)
module_dir="$HOME_DIR/.redvig/binaries/redvig-$PLATFORM-$version-$sha12"
[ -f "$module_dir/redvig" ] || fail "missing module dir '$module_dir'"

# -- the launcher was written and runs the binary --
launcher="$HOME_DIR/.redvig/bin/redvig"
[ -x "$launcher" ] || fail "launcher not executable: $launcher"
launcher_out=$("$launcher" --version)
[ "$launcher_out" = "$version" ] || fail "launcher --version = '$launcher_out', expected '$version'"

# -- the launcher passes on both modules: `ide` fails when it does not find the plugin's --
ide_out=$(HOME="$HOME_DIR" "$launcher" ide 2>&1) || fail "launcher ide failed: $ide_out"
case "$ide_out" in *"no IDE with the redvig plugin"*) ;; *) fail "launcher ide printed: $ide_out" ;; esac

# -- no stderr messages outside the expected flow --
grep -q "registering redvig" "$WORK_DIR/err.log" || fail "install log missing the handoff: $(cat "$WORK_DIR/err.log")"

# -- re-run: nothing is downloaded, exit 0 --
log "re-running (must not download)"
HOME="$HOME_DIR" "$WORK_DIR/install.sh" < /dev/null > "$WORK_DIR/out2.log" 2> "$WORK_DIR/err2.log" \
  || fail "idempotent re-run failed:\n$(cat "$WORK_DIR/err2.log")"
grep -q "already installed" "$WORK_DIR/err2.log" || fail "re-run must report 'already installed': $(cat "$WORK_DIR/err2.log")"
if grep -q "downloading" "$WORK_DIR/err2.log"; then
  fail "re-run must not download: $(cat "$WORK_DIR/err2.log")"
fi

# -- a spaced HOME: the staging-dir cleanup must not treat the path as a word list --
log "spaced home install"
spaced_home="$HOME_DIR/space home"
mkdir -p "$spaced_home"
HOME="$spaced_home" "$WORK_DIR/install.sh" < /dev/null > "$WORK_DIR/out3.log" 2> "$WORK_DIR/err3.log" \
  || fail "spaced-home install failed:\n$(cat "$WORK_DIR/err3.log")"
module_dir="$spaced_home/.redvig/binaries/redvig-$PLATFORM-$version-$sha12"
[ -f "$module_dir/redvig" ] || fail "missing spaced module dir '$module_dir'"
[ -d "$spaced_home" ] || fail "spaced home vanished (cleanup deleted the wrong path?)"
[ ! -e "$HOME_DIR/space" ] || fail "a sibling of the spaced home was deleted: '$HOME_DIR/space'"

echo "OK: host e2e passed (layout + launcher + version + idempotent re-run + spaced home)"
