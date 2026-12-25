#!/bin/sh
# The usage event against a local HTTPS server; see telemetry_e2e.py.
# Usage: telemetry_e2e.sh FIXTURE_CORE SHIPPED_CORE TEST_PY PRIVACY_PAGE SPEC
set -eu

# The shipped core must not have the test seams.
if grep -q REDVIG_TEST_ "$2"; then
  echo "FAIL: the shipped core reads REDVIG_TEST_* variables" >&2
  exit 1
fi

work=$(mktemp -d /tmp/redvig-telemetry.XXXXXX)
trap 'rm -rf "$work"' EXIT
trap 'exit 1' TERM INT
openssl req -x509 -newkey rsa:2048 -keyout "$work/ca.key" -out "$work/ca.crt" -days 1 -nodes -subj "/CN=redvig-test-ca" 2>/dev/null
openssl req -newkey rsa:2048 -keyout "$work/server.key" -out "$work/server.csr" -nodes -subj "/CN=localhost" 2>/dev/null
printf 'subjectAltName=IP:127.0.0.1,DNS:localhost\n' > "$work/server.ext"
openssl x509 -req -in "$work/server.csr" -CA "$work/ca.crt" -CAkey "$work/ca.key" -CAcreateserial \
  -out "$work/server.crt" -days 1 -extfile "$work/server.ext" 2>/dev/null
python3 "$3" "$work" "$1" "$2" "$4" "$5"
