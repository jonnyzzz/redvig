#!/bin/sh
# PowerShell parse check on the rendered install.ps1: the parser must accept
# the rendered script (specs/distribution/test-strategy.md, Layer 1).
# Skips when no PowerShell host is on PATH (e.g. POSIX lanes that have no pwsh
# by design).
#
# Args: the rendered scripts (install.ps1 among them).
set -eu

ps_path=
for arg in "$@"; do
  if [ "$(basename "$arg")" = "install.ps1" ]; then
    ps_path="$arg"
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
ps_path_parent=$(dirname "$ps_path")
case "$ps_path_parent" in
  /*) ;;
  *) ps_path_parent="$PWD/$ps_path_parent" ;;
esac
PS_FILE="$ps_path_parent/$(basename "$ps_path")" \
  "$ps_exe" -NoProfile -Command "try { \$tokens = [System.Management.Automation.PSParser]::Tokenize([System.IO.File]::ReadAllText(\$env:PS_FILE), [ref]\$null); if (\$tokens -eq \$null) { throw 'no tokens' }; Write-Host 'OK: install.ps1 parses' } catch { Write-Error \$_; exit 1 }"
