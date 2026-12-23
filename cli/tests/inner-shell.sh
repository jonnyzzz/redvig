#!/bin/sh
# Runs INSIDE one non-root-user container (one shell case per container).
# Env (set by docker create -e): HOME=/home/testuser SHELL=<shell> PATH=/bin:/usr/bin
#                              REDVIG_MODULES=redvig REDVIG_MODULE_REDVIG=/redvig
# Args: <expected-version-file>
set -eu

expected="$(cat "$1")"
shell="${SHELL:-/bin/sh}"
shellname="$(basename "$shell")"

echo "--- install with SHELL=$shell (user: $(id -un)) ---"
log="/tmp/install-$shellname.log"

/redvig install redvig > "$log" 2>&1

# Installer-ID contract: the launcher clears any inherited ID (unset line)
# and never exports it.
launcher="$HOME/.redvig/bin/redvig"
if [ ! -f "$launcher" ]; then
    echo "error: install did not write the launcher" >&2
    cat "$log" >&2
    exit 1
fi
if ! grep -q '^unset REDVIG_INSTALL_SCRIPT_ID$' "$launcher"; then
    echo "error: launcher lacks the 'unset REDVIG_INSTALL_SCRIPT_ID' line" >&2
    cat "$launcher" >&2
    exit 1
fi
if grep -q 'export REDVIG_INSTALL_SCRIPT_ID' "$launcher"; then
    echo "error: launcher must never export REDVIG_INSTALL_SCRIPT_ID" >&2
    cat "$launcher" >&2
    exit 1
fi

case "$shellname" in
  bash|zsh)
    echo "--- fresh login shell: $shell ---"
    found="$("$shell" -l -c 'command -v redvig')"
    echo "login shell found: $found"
    if [ -z "$found" ]; then
        echo "error: login shell found no redvig" >&2
        exit 1
    fi
    got="$("$shell" -l -c 'redvig --version')"
    echo "login shell reports version: $got"
    if [ "$got" != "$expected" ]; then
        echo "error: expected version '$expected' from the login shell, got '$got'" >&2
        exit 1
    fi
    ;;
  *)
    echo "--- sh printed-line check (printed by install, not a profile) ---"
    line="$(sed -n 's/^[[:space:]]*\(export PATH=.*\)$/\1/p' "$log" | head -1)"
    if [ -z "$line" ]; then
        echo "error: install printed no export PATH line for sh" >&2
        cat "$log" >&2
        exit 1
    fi
    printf '%s\n' "$line" > /tmp/line.sh
    got="$(sh -c '. /tmp/line.sh; redvig --version')"
    echo "printed line yields: $got"
    if [ "$got" != "$expected" ]; then
        echo "error: expected version '$expected' from the printed line, got '$got'" >&2
        cat "$log" >&2
        exit 1
    fi
    ;;
esac

echo "=== $shell done ==="
