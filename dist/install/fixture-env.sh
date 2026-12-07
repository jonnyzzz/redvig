#!/bin/sh
# Shared fixture machinery for the hermetic host end-to-end lanes: builds a
# fixture archive from the local binary, generates a test CA, serves the
# fixtures over localhost HTTPS (python3), renders the scripts with the local
# binary, and runs install.sh with a temp HOME.
#
# This file is meant to be SOURCED by the lane scripts. Functions:
#   setup_work      - mkdir the work dir, detect the host platform, build the
#                     fixture archive (host binary), generate the test CA/cert
#   start_server    - start the fixture HTTPS server (prints the port line via
#                     the port file)
#   render_fixtures - write the fixture modules.json + render install.sh/.ps1
#   teardown        - kill the server and clean the work dir (via the caller's
#                     trap: this file registers no trap itself)
#
# Globals used by the lane:
#   WORK_DIR          - temporary work dir (created by setup_work)
#   PLATFORM          - "<os>-<arch>" of the host
#   FIXTURE_SHA       - sha256 of the fixture archive
#   FIXTURE_SIZE      - size of the fixture archive
#   CA_FILE           - test CA (chain cert)
#   PORT              - the fixture server port (after start_server)

set -eu

detect_platform() {
  case "$(uname -s)" in
    Darwin*) os=macos ;;
    Linux*)  os=linux ;;
    *)       echo "unsupported OS: $(uname -s)" >&2; return 1 ;;
  esac
  case "$(uname -m)" in
    arm64|aarch64) arch=arm64 ;;
    x86_64|amd64)  arch=x64 ;;
    *)             echo "unsupported arch: $(uname -m)" >&2; return 1 ;;
  esac
  PLATFORM="$os-$arch"
}

setup_work() {
  # $1 installgen, $2 redvig binary, $3 version, $4 template-sh, $5 template-ps
  installgen_bin="$1"
  redvig_bin="$2"
  version="$3"
  template_sh="$4"
  template_ps="$5"

  WORK_DIR="$(mktemp -d /tmp/redvig-e2e.XXXXXX)"
  mkdir -p "$WORK_DIR/fixtures"

  detect_platform

  # The fixture archive holds the binary at the root, like the real release
  # archive (see specs/cli/rust.md). The file name must match the URL path the
  # renderer bakes into the table.
  cp "$redvig_bin" "$WORK_DIR/redvig"
  chmod 0755 "$WORK_DIR/redvig"
  mkdir -p "$WORK_DIR/fixtures"
  fixture_filename="redvig-$version-$PLATFORM.tar.gz"
  tar -czf "$WORK_DIR/fixtures/$fixture_filename" -C "$WORK_DIR" redvig
  FIXTURE_SHA=$(sha_of "$WORK_DIR/fixtures/$fixture_filename")
  FIXTURE_SIZE=$(wc -c < "$WORK_DIR/fixtures/$fixture_filename" | tr -d ' ')

  # Test CA + a server certificate for 127.0.0.1 / localhost.
  openssl req -x509 -newkey rsa:2048 -keyout "$WORK_DIR/ca.key" -out "$WORK_DIR/ca.crt" -days 1 -nodes -subj "/CN=redvig-test-ca" >/dev/null 2>&1
  openssl req -newkey rsa:2048 -keyout "$WORK_DIR/server.key" -out "$WORK_DIR/server.csr" -nodes -subj "/CN=127.0.0.1" >/dev/null 2>&1
  printf '[san]\nsubjectAltName=IP:127.0.0.1,DNS:localhost\n' > "$WORK_DIR/server.ext"
  openssl x509 -req -in "$WORK_DIR/server.csr" -CA "$WORK_DIR/ca.crt" -CAkey "$WORK_DIR/ca.key" \
    -CAcreateserial -out "$WORK_DIR/server.crt" -days 1 -extensions san -extfile "$WORK_DIR/server.ext" >/dev/null 2>&1

  CA_FILE="$WORK_DIR/ca.crt"
}

sha_of() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -c1-64
  else
    shasum -a 256 "$1" | cut -c1-64
  fi
}

start_server() {
  python3 - "$WORK_DIR" <<'PY' &
import http.server
import os
import sys
import ssl

workdir = sys.argv[1]
fixtures = os.path.join(workdir, "fixtures")
certfile = os.path.join(workdir, "server.crt")
keyfile = os.path.join(workdir, "server.key")
port_file = os.path.join(workdir, "port")


class Handler(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *args):
        pass


ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain(certfile=certfile, keyfile=keyfile)

os.chdir(fixtures)
listener = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
port = listener.server_address[1]
with open(port_file, "w") as f:
    f.write(str(port))
listener.socket = ctx.wrap_socket(listener.socket, server_side=True)
listener.serve_forever()
PY
  server_pid=$!

  i=0
  while [ ! -s "$WORK_DIR/port" ]; do
    if [ "$i" -gt 200 ]; then
      echo "fixture server did not start" >&2
      kill "$server_pid" 2>/dev/null || true
      exit 1
    fi
    sleep 0.1
    i=$((i + 1))
  done
  PORT=$(cat "$WORK_DIR/port")
}

# Write the fixture modules.json (all five platforms; only the detected one is
# real, the rest are inert placeholders) and render the scripts.
render_fixtures() {
  python3 - "$WORK_DIR" "$PLATFORM" "$version" "$PORT" "$FIXTURE_SHA" "$FIXTURE_SIZE" <<'PY'
import json
import os
import sys

workdir, platform, version, port, sha, size = (
    sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4], sys.argv[5], int(sys.argv[6])
)

platforms = {
    "linux-x64": {"ext": "tar.gz", "path": "redvig"},
    "linux-arm64": {"ext": "tar.gz", "path": "redvig"},
    "macos-arm64": {"ext": "tar.gz", "path": "redvig"},
    "windows-x64": {"ext": "zip", "path": "redvig.exe"},
    "windows-arm64": {"ext": "zip", "path": "redvig.exe"},
}

rows = {}
for key, spec in platforms.items():
    ext = spec["ext"]
    url = "https://127.0.0.1:%s/redvig-%s-%s.%s" % (port, version, key, ext)
    if key == platform and not os.environ.get("TAMPER_SHA"):
        row = {
            "id": "redvig",
            "version": version,
            "url": url,
            "sha256": sha,
            "size": size,
            "format": "zip" if ext == "zip" else "tar.gz",
            "path": spec["path"],
        }
    else:
        row = {
            "id": "redvig",
            "version": version,
            "url": url,
            "sha256": "0" * 64,
            "size": 0,
            "format": "zip" if ext == "zip" else "tar.gz",
            "path": spec["path"],
        }
    rows[key] = [row]

if os.environ.get("TAMPER_SHA"):
    rows[platform][0]["sha256"] = "0" * 64
    rows[platform][0]["size"] = 0

with open(f"{workdir}/modules.json", "w") as f:
    json.dump({"platforms": rows}, f, indent=2)
PY

  "$installgen_bin" render \
    --version "$version" \
    --modules "$WORK_DIR/modules.json" \
    --template-sh "$template_sh" \
    --template-ps "$template_ps" \
    --out-sh "$WORK_DIR/install.sh" \
    --out-ps "$WORK_DIR/install.ps1" || {
      echo "render failed for fixture table" >&2
      exit 1
    }
  # the rendered install.sh is an executable artifact
  chmod 0755 "$WORK_DIR/install.sh"
}

teardown() {
  if [ -n "${server_pid:-}" ]; then
    kill "$server_pid" 2>/dev/null || true
  fi
  if [ -n "${WORK_DIR:-}" ]; then
    rm -rf "$WORK_DIR"
  fi
}
