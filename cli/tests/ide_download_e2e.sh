#!/bin/sh
# `ide download` and `ide start` with a fake IDE; see ide_download_e2e.py.
# Usage: ide_download_e2e.sh FIXTURE_CORE SHIPPED_CORE TEST_PY
set -eu

# The shipped core must not have the test seams.
if grep -q REDVIG_TEST_IDE "$2"; then
  echo "FAIL: the shipped core reads REDVIG_TEST_IDE_* variables" >&2
  exit 1
fi

work=$(mktemp -d /tmp/redvig-ide.XXXXXX)
name=${work##*/}

# images FIELD: a column of `hdiutil info` for the disk images of this test, and of no others.
images() {
  hdiutil info | awk -v name="$name/" -v field="$1" '
    /^image-path/ { ours = index($0, name) }
    ours && field == "device" && /^\/dev\/disk[0-9]+[ \t]/ { print $1 }
    ours && field == "pid" && /^process ID/ { print $4 }'
}

# Also after a failure or a timeout, when Bazel gives us 15 s: no image stays attached.
cleanup() {
  trap '' TERM INT
  set +e
  pkill -9 -f "$name/"
  if [ "$(uname -s)" = Darwin ]; then
    for device in $(images device); do
      # hdiutil has no time limit, and it hangs when macOS is stuck.
      perl -e 'alarm 4; exec @ARGV' hdiutil detach -force "$device" >&2
    done
    mount | sed -n "s|^/dev/.* on \(.*$name/.*\) (.*|\1|p" | while read -r mounted; do umount -f "$mounted"; done
    for pid in $(images pid); do
      case "$(ps -o comm= -p "$pid")" in *diskimages-helper) kill -9 "$pid" ;; esac
    done
  fi
  rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 1' TERM INT
openssl req -x509 -newkey rsa:2048 -keyout "$work/ca.key" -out "$work/ca.crt" -days 1 -nodes -subj "/CN=redvig-test-ca" 2>/dev/null
openssl req -newkey rsa:2048 -keyout "$work/server.key" -out "$work/server.csr" -nodes -subj "/CN=localhost" 2>/dev/null
printf 'subjectAltName=IP:127.0.0.1,DNS:localhost\n' > "$work/server.ext"
openssl x509 -req -in "$work/server.csr" -CA "$work/ca.crt" -CAkey "$work/ca.key" -CAcreateserial \
  -out "$work/server.crt" -days 1 -extfile "$work/server.ext" 2>/dev/null
python3 "$3" "$work" "$1"
