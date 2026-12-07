#!/bin/sh
# PowerShell parse check on the rendered install.ps1: the parser must accept
# the rendered script (specs/distribution/test-strategy.md, Layer 1).
# Skips when no PowerShell host is on PATH (e.g. POSIX lanes that have no pwsh
# by design).
#
# Args: the rendered scripts (install.ps1 among them).
set -eu

_here=$(dirname -- "$0")
_lib=
for _c in "$_here/resolve_arg.sh" \
    "$_here/dist/install/resolve_arg.sh" \
    "./dist/install/resolve_arg.sh" \
    "${RUNFILES_DIR:-}/_main/dist/install/resolve_arg.sh" \
    "${RUNFILES_DIR:-}/dist/install/resolve_arg.sh"; do
  if [ -n "$_c" ] && [ -f "$_c" ]; then _lib="$_c"; break; fi
done
if [ -z "$_lib" ] && [ -n "${RUNFILES_MANIFEST_FILE:-}" ] && [ -f "$RUNFILES_MANIFEST_FILE" ]; then
  _lib=$(awk -v key="_main/dist/install/resolve_arg.sh" 'index($0, key " ") == 1 { print substr($0, length(key) + 2); exit }' "$RUNFILES_MANIFEST_FILE" 2>/dev/null)
fi
if [ -z "$_lib" ] || [ ! -f "$_lib" ]; then
  echo "FAIL: resolve_arg.sh not found" >&2
  exit 1
fi
. "$_lib"

ps_path=
for arg in "$@"; do
  if [ "$(basename -- "$arg")" = "install.ps1" ]; then
    ps_path=$(resolve_arg "$arg")
    break
  fi
done
[ -n "$ps_path" ] || { echo "FAIL: install.ps1 not found in args: $*" >&2; exit 1; }

ps_exe=
for cand in powershell.exe pwsh powershell pwsh.exe; do
  if command -v "$cand" >/dev/null 2>&1; then ps_exe="$cand"; break; fi
done
if [ -z "$ps_exe" ]; then
  echo "OK: install.ps1 parser check skipped (no PowerShell on PATH)"
  exit 0
fi

# Tokenize with the full parser: both a parse error and Set-StrictMode-unsafe
# content fail. The path is passed through the environment so quoting is safe.
PS_FILE="$ps_path" \
  "$ps_exe" -NoProfile -Command "try { \$tokens = [System.Management.Automation.PSParser]::Tokenize([System.IO.File]::ReadAllText(\$env:PS_FILE), [ref]\$null); if (\$tokens -eq \$null) { throw 'no tokens' }; Write-Host 'OK: install.ps1 parses' } catch { Write-Error \$_; exit 1 }"
