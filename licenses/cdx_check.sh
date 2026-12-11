#!/bin/sh
# Validate every licenses/*.cdx.json against the required-fields rules in
# specs/distribution/licenses.md. No network access is used.
# Usage: cdx_check.sh LICENSE_FILE...
set -eu

# Locate a Python 3 interpreter (host tool, exactly like shellcheck elsewhere).
for candidate in python3 python3.13 python3.12 python3.11 python3.10 python3.9 python3.8 python; do
  if command -v "$candidate" >/dev/null 2>&1; then
    python3="$candidate"
    break
  fi
done
if [ -z "${python3:-}" ]; then
  echo "error: python3 not found on PATH" >&2
  exit 1
fi

exec "$python3" "$(dirname "$0")/cdx_check.py" "$@"
