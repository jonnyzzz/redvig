#!/bin/sh
# macOS native lane: run the rendered install.sh with the real core, from
# bash, zsh and sh, in a fresh $HOME and under the PATH scenarios from
# specs/distribution/test-strategy.md (layer 3):
#
#   fresh install via sh/bash/zsh (layout + launcher + version + re-run)
#   bin already on PATH          -> no profile edit
#   writable ~/.local/bin on PATH -> symlink created, no profile edit
#   neither (zsh, no ZDOTDIR)    -> ~/.zprofile block; fresh login shell finds it
#   neither (zsh, ZDOTDIR)       -> the ZDOTDIR .zprofile block
#   neither (bash, .profile)     -> .profile gets the block (bash reads it)
#   neither (bash, nothing)      -> ~/.bash_profile block (macOS fallback)
#   re-run from a fresh login shell
#
# Usage: macos_native.sh INSTALLGEN REDVIG_BIN VERSION_FILE TEMPLATE_SH TEMPLATE_PS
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
script_id="$("$INSTALLGEN" script-id "$WORK_DIR/install.sh")"
export CURL_CA_BUNDLE="$CA_FILE"

log() { echo "[macos-native] $*"; }
fail() { echo "FAIL: $*" >&2; exit 1; }

touched_homes=
cleanup() {
  # Home dirs may contain spaces; accumulate newline-separated and split on
  # the newline only.
  if [ -n "$touched_homes" ]; then
    OLD_IFS=$IFS
    IFS='
'
    for d in $touched_homes; do
      if [ -n "$d" ]; then
        rm -rf "$d" 2>/dev/null
      fi
    done
    IFS=$OLD_IFS
  fi
  teardown
}
trap 'cleanup' EXIT

fresh_home() {
  h="$(mktemp -d /tmp/redvig-macos-home.XXXXXX)"
  touched_homes="$touched_homes${touched_homes:+
}$h"
  echo "$h"
}

sha12=$(printf '%s' "$FIXTURE_SHA" | cut -c1-12)
fixture_archive="$WORK_DIR/fixtures/redvig-$version-$PLATFORM.tar.gz"

check_layout() {
  home="$1"
  module_dir="$home/.redvig/binaries/redvig-$PLATFORM-$version-$sha12"
  [ -f "$module_dir/redvig" ] || fail "missing module dir '$module_dir'"
  launcher="$home/.redvig/bin/redvig"
  [ -x "$launcher" ] || fail "launcher not executable: $launcher"
  out=$("$launcher" --version)
  [ "$out" = "$version" ] || fail "launcher --version = '$out', expected '$version'"
  launcher_version=$(sed -n 's/^# redvig launcher version: //p' "$launcher")
  [ "$launcher_version" = "$version" ] || fail "launcher version line = '$launcher_version', expected '$version'"
  grep -q "redvig installer id: $script_id" "$launcher"     || fail "launcher is missing the script ID"
}

# -- fresh install via each shell ------------------------------------------

for shell in /bin/sh /bin/bash /bin/zsh; do
  name=$(basename "$shell")
  home="$(fresh_home)"
  log "fresh install via $name"
  HOME="$home" SHELL="$shell" PATH="/bin:/usr/bin" "$shell" "$WORK_DIR/install.sh" < /dev/null \
    > "$WORK_DIR/out-$name.log" 2> "$WORK_DIR/err-$name.log" \
    || fail "install.sh via $name failed:\n$(cat "$WORK_DIR/err-$name.log")"
  check_layout "$home"
  # idempotent re-run: no download, exit 0, reports 'already installed'
  HOME="$home" SHELL="$shell" PATH="/bin:/usr/bin" "$shell" "$WORK_DIR/install.sh" < /dev/null \
    > "$WORK_DIR/out2-$name.log" 2> "$WORK_DIR/err2-$name.log" \
    || fail "idempotent re-run via $name failed:\n$(cat "$WORK_DIR/err2-$name.log")"
  grep -q "already installed" "$WORK_DIR/err2-$name.log" \
    || fail "re-run via $name must report 'already installed': $(cat "$WORK_DIR/err2-$name.log")"
done

# -- PATH scenarios -----------------------------------------------------------

# 1. bin already on PATH: no profile edit at all
home="$(fresh_home)"
mkdir -p "$home/.redvig/bin"
log "PATH case: bin already on PATH"
HOME="$home" SHELL=/bin/zsh PATH="$home/.redvig/bin:/bin:/usr/bin" /bin/zsh "$WORK_DIR/install.sh" < /dev/null \
  > "$WORK_DIR/out-path1.log" 2> "$WORK_DIR/err-path1.log" \
  || fail "bin-on-PATH install failed:\n$(cat "$WORK_DIR/err-path1.log")"
check_layout "$home"
[ ! -e "$home/.zprofile" ] || fail "bin-on-PATH case must not create .zprofile"
[ ! -e "$home/.profile" ]  || fail "bin-on-PATH case must not create .profile"
[ ! -e "$home/.bash_profile" ] || fail "bin-on-PATH case must not create .bash_profile"

# 2. writable ~/.local/bin on PATH: symlink created, no profile edit
home="$(fresh_home)"
mkdir -p "$home/.local/bin"
log "PATH case: writable ~/.local/bin on PATH"
HOME="$home" SHELL=/bin/zsh PATH="$home/.local/bin:/bin:/usr/bin" /bin/zsh "$WORK_DIR/install.sh" < /dev/null \
  > "$WORK_DIR/out-path2.log" 2> "$WORK_DIR/err-path2.log" \
  || fail "symlink-path install failed:\n$(cat "$WORK_DIR/err-path2.log")"
check_layout "$home"
[ -L "$home/.local/bin/redvig" ] || fail "expected a symlink in ~/.local/bin"
[ -n "$(readlink "$home/.local/bin/redvig")" ] || fail "readlink returned empty"
[ ! -e "$home/.zprofile" ] || fail "symlink case must not create .zprofile"
[ ! -e "$home/.profile" ]  || fail "symlink case must not create .profile"

# 3. neither on PATH (zsh, no ZDOTDIR): ~/.zprofile block; fresh login shell finds redvig
home="$(fresh_home)"
log "PATH case: bare zsh (profile block)"
HOME="$home" SHELL=/bin/zsh PATH="/bin:/usr/bin" /bin/zsh "$WORK_DIR/install.sh" < /dev/null \
  > "$WORK_DIR/out-path3.log" 2> "$WORK_DIR/err-path3.log" \
  || fail "profile-block install failed:\n$(cat "$WORK_DIR/err-path3.log")"
check_layout "$home"
[ -f "$home/.zprofile" ] || fail "expected ~/.zprofile"
grep -q '# >>> redvig >>>' "$home/.zprofile" || fail ".zprofile must contain the redvig block"
log "fresh login shell finds the launcher (zsh -l)"
HOME="$home" /bin/zsh -l -c 'command -v redvig >/dev/null && redvig --version' \
  > "$WORK_DIR/out-login.log" 2>&1 \
  || fail "fresh zsh login shell did not find redvig:\n$(cat "$WORK_DIR/out-login.log")"
grep -q "$version" "$WORK_DIR/out-login.log" || fail "fresh login shell printed wrong version:\n$(cat "$WORK_DIR/out-login.log")"

# 4. neither on PATH (zsh, ZDOTDIR): the ZDOTDIR .zprofile gets the block
home="$(fresh_home)"
zd_dir="$home/.zdir"
mkdir -p "$zd_dir"
log "PATH case: zsh with ZDOTDIR"
HOME="$home" SHELL=/bin/zsh ZDOTDIR="$zd_dir" PATH="/bin:/usr/bin" /bin/zsh "$WORK_DIR/install.sh" < /dev/null \
  > "$WORK_DIR/out-path4.log" 2> "$WORK_DIR/err-path4.log" \
  || fail "ZDOTDIR profile-block install failed:\n$(cat "$WORK_DIR/err-path4.log")"
check_layout "$home"
[ -f "$zd_dir/.zprofile" ] || fail "expected \$ZDOTDIR/.zprofile"
grep -q '# >>> redvig >>>' "$zd_dir/.zprofile" || fail "ZDOTDIR .zprofile must contain the redvig block"
[ ! -e "$home/.zprofile" ] || fail "ZDOTDIR case must not create ~/.zprofile"
log "fresh ZDOTDIR login shell finds the launcher"
HOME="$home" ZDOTDIR="$zd_dir" /bin/zsh -l -c 'command -v redvig >/dev/null && redvig --version' \
  > "$WORK_DIR/out-login2.log" 2>&1 \
  || fail "fresh ZDOTDIR login shell did not find redvig:\n$(cat "$WORK_DIR/out-login2.log")"
grep -q "$version" "$WORK_DIR/out-login2.log" || fail "fresh ZDOTDIR login shell printed wrong version:\n$(cat "$WORK_DIR/out-login2.log")"

# 5. neither on PATH (bash, .profile present): block goes to .profile
home="$(fresh_home)"
printf 'echo existing profile contents\n' > "$home/.profile"
log "PATH case: bash with an existing .profile"
HOME="$home" SHELL=/bin/bash PATH="/bin:/usr/bin" /bin/bash "$WORK_DIR/install.sh" < /dev/null \
  > "$WORK_DIR/out-path5.log" 2> "$WORK_DIR/err-path5.log" \
  || fail "bash-with-.profile install failed:\n$(cat "$WORK_DIR/err-path5.log")"
check_layout "$home"
grep -q '# >>> redvig >>>' "$home/.profile" || fail ".profile must contain the redvig block"
grep -q 'echo existing profile contents' "$home/.profile" || fail ".profile contents must be preserved"
[ ! -e "$home/.bash_profile" ] || fail ".profile must win over .bash_profile"

# 6. neither on PATH (bash, nothing): block goes to ~/.bash_profile (macOS fallback)
home="$(fresh_home)"
log "PATH case: bash with nothing (macOS fallback)"
HOME="$home" SHELL=/bin/bash PATH="/bin:/usr/bin" /bin/bash "$WORK_DIR/install.sh" < /dev/null \
  > "$WORK_DIR/out-path6.log" 2> "$WORK_DIR/err-path6.log" \
  || fail "bash-fallback install failed:\n$(cat "$WORK_DIR/err-path6.log")"
check_layout "$home"
[ -f "$home/.bash_profile" ] || fail "expected ~/.bash_profile (macOS fallback)"
grep -q '# >>> redvig >>>' "$home/.bash_profile" || fail ".bash_profile must contain the redvig block"
[ ! -e "$home/.profile" ] || fail ".bash_profile fallback must not create .profile"
[ ! -e "$home/.bash_login" ] || fail ".bash_profile fallback must not create .bash_login"
log "fresh bash login shell finds the launcher"
HOME="$home" /bin/bash -l -c 'command -v redvig >/dev/null && redvig --version' \
  > "$WORK_DIR/out-login3.log" 2>&1 \
  || fail "fresh bash login shell did not find redvig:\n$(cat "$WORK_DIR/out-login3.log")"
grep -q "$version" "$WORK_DIR/out-login3.log" || fail "fresh bash login shell printed wrong version:\n$(cat "$WORK_DIR/out-login3.log")"

log "re-run from a fresh login shell (idempotent, no download)"
home="$(fresh_home)"
HOME="$home" SHELL=/bin/zsh PATH="/bin:/usr/bin" /bin/zsh "$WORK_DIR/install.sh" < /dev/null \
  > "$WORK_DIR/out-login4.log" 2> "$WORK_DIR/err-login4.log" \
  || fail "install failed:\n$(cat "$WORK_DIR/err-login4.log")"
HOME="$home" /bin/zsh -l -c "$WORK_DIR/install.sh" < /dev/null \
  > "$WORK_DIR/out-login5.log" 2> "$WORK_DIR/err-login5.log" \
  || fail "re-run via the sourced profile failed:\n$(cat "$WORK_DIR/err-login5.log")"
grep -q "already installed" "$WORK_DIR/err-login5.log" \
  || fail "re-run must report 'already installed': $(cat "$WORK_DIR/err-login5.log")"

# A direct `redvig install redvig` re-run keeps the script ID.
direct_home="$(fresh_home)"
HOME="$direct_home" SHELL=/bin/zsh PATH="/bin:/usr/bin" /bin/zsh "$WORK_DIR/install.sh" < /dev/null \
  > "$WORK_DIR/out-direct.log" 2> "$WORK_DIR/err-direct.log" \
  || fail "install failed:\n$(cat "$WORK_DIR/err-direct.log")"
launcher="$direct_home/.redvig/bin/redvig"
HOME="$direct_home" "$launcher" install redvig > "$WORK_DIR/direct.log" 2> "$WORK_DIR/err-direct.log" \
  || fail "direct install failed:\n$(cat "$WORK_DIR/err-direct.log")"
grep -q "redvig installer id: $script_id" "$launcher" \
  || fail "launcher lost the script ID after a direct install"

echo "OK: macOS native lane passed (shells + PATH scenarios)"
