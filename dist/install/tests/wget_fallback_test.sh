#!/bin/sh
# Missing-curl falls back to wget. Needs wget on the host; Linux only.
#
# Usage: wget_fallback_test.sh INSTALLGEN REDVIG_BIN VERSION_FILE TEMPLATE_SH TEMPLATE_PS
set -eu

. "$(dirname "$0")/fixture-env.sh"

INSTALLGEN="$1"
REDVIG="$2"
VERSION_FILE="$3"
TEMPLATE_SH="$4"
TEMPLATE_PS="$5"

version=$(tr -d '[:space:]' < "$VERSION_FILE")
[ -n "$version" ] || { echo "error: empty version" >&2; exit 1; }

setup_work "$INSTALLGEN" "$REDVIG" "$version" "$TEMPLATE_SH" "$TEMPLATE_PS"
start_server
render_fixtures

# A PATH with wget and everything except curl.
bin_dir="$(mktemp -d /tmp/redvig-wget-bin.XXXXXX)"

HOME_DIR="$(mktemp -d /tmp/redvig-wget-home.XXXXXX)"
trap 'teardown; rm -rf "$HOME_DIR" "$bin_dir"' EXIT

# symlink every tool the script needs (except curl) into a restricted bin dir.
for tool in sh uname tr command mv mkdir find rm chmod tar gzip gunzip sha256sum shasum cut awk sort head dirname sed cat; do
  if command -v "$tool" >/dev/null 2>&1; then
    ln -s "$(command -v "$tool")" "$bin_dir/$tool"
  fi
done
ln -s "$(command -v wget)" "$bin_dir/wget"

# Tell wget to trust the test CA.
printf 'ca_certificate = %s\n' "$CA_FILE" > "$HOME_DIR/.wgetrc"

log() { echo "[wget-fallback] $*"; }

output="$WORK_DIR/wget.log"
HOME="$HOME_DIR" PATH="$bin_dir" "$WORK_DIR/install.sh" < /dev/null > "$output" 2>&1 \
  || { echo "FAIL: wget fallback install failed:\n$(cat "$output")" >&2; exit 1; }
grep -q "downloading" "$output" || { echo "FAIL: expected the install to download:\n$(cat "$output")" >&2; exit 1; }

sha12=$(printf '%s' "$FIXTURE_SHA" | cut -c1-12)
module_dir="$HOME_DIR/.redvig/binaries/redvig-$PLATFORM-$version-$sha12"
[ -f "$module_dir/redvig" ] || { echo "FAIL: module not installed: $module_dir" >&2; exit 1; }
[ -x "$HOME_DIR/.redvig/bin/redvig" ] || { echo "FAIL: launcher not executable" >&2; exit 1; }

echo "OK: wget fallback install passed"
