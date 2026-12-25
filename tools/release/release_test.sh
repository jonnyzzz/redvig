#!/bin/sh
# Runs release_test.py with the host's Python. Usage: release_test.sh RELEASE_TEST_PY ARG...
set -eu
exec python3 "$@"
