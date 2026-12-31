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
#                     the port file; requests.log gets the path of each request)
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
#   SERVER_HOST       - the service name/host the baked URLs point at
#   SERVER_PORT       - the port the baked URLs point at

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
  # $1 installgen, $2 redvig binary, $3 version, $4 template-sh, $5 template-ps,
  # $6 platform (optional; default: detect from uname)
  installgen_bin="$1"
  redvig_bin="$2"
  version="$3"
  template_sh="$4"
  template_ps="$5"
  platform_override="${6:-}"

  WORK_DIR="$(mktemp -d /tmp/redvig-e2e.XXXXXX)"
  mkdir -p "$WORK_DIR/fixtures"

  if [ -n "$platform_override" ]; then
    PLATFORM="$platform_override"
  else
    detect_platform
  fi

  # The fixture archive holds the binary at the root, like the real release
  # archive (see specs/cli/rust.md). The file name must match the URL path the
  # renderer bakes into the table.
  cp "$redvig_bin" "$WORK_DIR/redvig"
  chmod 0755 "$WORK_DIR/redvig"
  mkdir -p "$WORK_DIR/fixtures"
  fixture_filename="redvig-$version-$PLATFORM.tar.gz"
  pack "$WORK_DIR/fixtures/$fixture_filename" "$WORK_DIR" redvig
  FIXTURE_SHA=$(sha_of "$WORK_DIR/fixtures/$fixture_filename")
  FIXTURE_SIZE=$(wc -c < "$WORK_DIR/fixtures/$fixture_filename" | tr -d ' ')

  # The second module of a release: the same layout, with placeholders for the JARs.
  mkdir -p "$WORK_DIR/ide/redvig/lib"
  echo plugin > "$WORK_DIR/ide/redvig/lib/redvig.jar"
  echo runtime > "$WORK_DIR/ide/redvig-runtime.jar"
  pack "$WORK_DIR/fixtures/redvig-intellij-$version.tar.gz" "$WORK_DIR/ide" redvig/lib/redvig.jar redvig-runtime.jar

  # The side-car name is deterministic from the test PID, so it can be baked
  # into the server cert's SAN even though the container starts later.
  sidecar_name="redvig-side-car-$$"
  # Test CA + a server certificate for the test endpoints.
  openssl req -x509 -newkey rsa:2048 -keyout "$WORK_DIR/ca.key" -out "$WORK_DIR/ca.crt" -days 1 -nodes -subj "/CN=redvig-test-ca" >/dev/null 2>&1
  openssl req -newkey rsa:2048 -keyout "$WORK_DIR/server.key" -out "$WORK_DIR/server.csr" -nodes -subj "/CN=127.0.0.1" >/dev/null 2>&1
  printf '[san]\nsubjectAltName=IP:127.0.0.1,DNS:localhost,DNS:%s\n' "$sidecar_name" > "$WORK_DIR/server.ext"
  openssl x509 -req -in "$WORK_DIR/server.csr" -CA "$WORK_DIR/ca.crt" -CAkey "$WORK_DIR/ca.key" \
    -CAcreateserial -out "$WORK_DIR/server.crt" -days 1 -extensions san -extfile "$WORK_DIR/server.ext" >/dev/null 2>&1

  CA_FILE="$WORK_DIR/ca.crt"
}

# pack ARCHIVE DIR ENTRY...
# BSD tar (macOS) stores xattr extended headers (e.g. com.apple.provenance)
# that Linux tar warns about; ask for a clean POSIX archive when supported.
pack() {
  archive=$1 dir=$2
  shift 2
  if tar --version 2>&1 | grep -q 'bsdtar'; then
    tar -czf "$archive" -C "$dir" --no-xattrs --no-mac-metadata "$@"
  else
    tar -czf "$archive" -C "$dir" "$@"
  fi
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
import socketserver
import sys
import ssl

workdir = sys.argv[1]
fixtures = os.path.join(workdir, "fixtures")
certfile = os.path.join(workdir, "server.crt")
keyfile = os.path.join(workdir, "server.key")
port_file = os.path.join(workdir, "port")


class Handler(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *args):
        with open(os.path.join(workdir, "requests.log"), "a") as f:
            f.write(self.path + "\n")


ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain(certfile=certfile, keyfile=keyfile)

os.chdir(fixtures)


class Server(http.server.ThreadingHTTPServer):
    def server_bind(self):
        # The one of HTTPServer asks the DNS for the name of this computer, which can take 30 seconds in a new VM.
        socketserver.TCPServer.server_bind(self)
        self.server_name, self.server_port = "localhost", self.server_address[1]


listener = Server(("0.0.0.0", 0), Handler)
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
SERVER_HOST=127.0.0.1
SERVER_PORT="$PORT"
}

# Write the fixture modules.json (all five platforms; only the detected one is
# real, the rest are inert placeholders) and render the scripts.
render_fixtures() {
  export WORK_DIR
  export PLATFORM
  export version
  export FIXTURE_SHA
  export FIXTURE_SIZE
  export SERVER_HOST
  export SERVER_PORT
  python3 - "$WORK_DIR" <<'PY'
import hashlib
import json
import os
import sys

workdir = sys.argv[1]
platform = os.environ["PLATFORM"]
version = os.environ["version"]
port = os.environ["SERVER_PORT"]
host = os.environ["SERVER_HOST"]
sha = os.environ["FIXTURE_SHA"]
size = int(os.environ["FIXTURE_SIZE"])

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
    url = "https://%s:%s/redvig-%s-%s.%s" % (host, port, version, key, ext)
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
    name = "redvig-intellij-%s.%s" % (version, ext)
    ide = open(f"{workdir}/fixtures/{name}", "rb").read() if ext == "tar.gz" else b""
    rows[key] = [row, {
        "id": "intellij",
        "version": version,
        "url": "https://%s:%s/%s" % (host, port, name),
        "sha256": hashlib.sha256(ide).hexdigest(),
        "size": len(ide),
        "format": ext,
        "path": "redvig/lib/redvig.jar",
    }]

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


# Start the fixture HTTPS side-car as a docker container, so the distro
# containers can reach it (the host side-car cannot be reached from
# containers, which run inside Docker Desktop's VM on macOS). Files are
# copied into the container with `docker cp` — no host paths are
# bind-mounted. Args: $1 docker
start_docker_sidecar() {
  docker_bin="$1"
  sidecar_network="redvig-install-net-$$"
  image="redvig-install-sidecar-nginx"

  if ! "$docker_bin" image inspect "$image" >/dev/null 2>&1; then
    build_dir="$WORK_DIR/sidecar-build"
    mkdir -p "$build_dir"
    cat > "$build_dir/default.conf" <<'NGINX'
server {
  listen 443 ssl;
  server_name _;
  ssl_certificate /etc/nginx/server.crt;
  ssl_certificate_key /etc/nginx/server.key;
  root /usr/share/nginx/html;
}
NGINX
    cat > "$build_dir/Dockerfile" <<'DOCKERFILE'
FROM nginx:alpine@sha256:7fc0fb4af7bf006aeb31aea88069976060f8f0a0a86b667126742cc17f4e31ae
COPY default.conf /etc/nginx/conf.d/default.conf
DOCKERFILE
    "$docker_bin" build -t "$image" "$build_dir" >/dev/null
  fi

  "$docker_bin" network create "$sidecar_network" >/dev/null
  # chmod first: cp keeps the source's mode and the nginx user needs read
  # access; the fixture archive and the cert must be world-readable. The key
  # is only read by the root master process, so it stays 0600.
  find "$WORK_DIR/fixtures" -type f -exec chmod 0644 {} +
  chmod 0644 "$WORK_DIR/server.crt"
  sidecar_cid="$("$docker_bin" create --name "$sidecar_name" --network "$sidecar_network" "$image")"
  "$docker_bin" cp "$WORK_DIR/fixtures/." "$sidecar_cid:/usr/share/nginx/html/"
  "$docker_bin" cp "$WORK_DIR/server.crt" "$sidecar_cid:/etc/nginx/server.crt"
  "$docker_bin" cp "$WORK_DIR/server.key" "$sidecar_cid:/etc/nginx/server.key"
  "$docker_bin" start "$sidecar_cid" >/dev/null

  i=0
  while [ "$i" -lt 60 ]; do
    state=$("$docker_bin" inspect -f '{{.State.Running}}' "$sidecar_name" 2>/dev/null || echo false)
    [ "$state" = "true" ] && break
    sleep 1
    i=$((i + 1))
  done
  if [ "$i" -ge 60 ]; then
    echo "fixture side-car did not start" >&2
    "$docker_bin" rm -f "$sidecar_name" >/dev/null 2>&1 || true
    "$docker_bin" network rm "$sidecar_network" >/dev/null 2>&1 || true
    exit 1
  fi

  SERVER_HOST="$sidecar_name"
  SERVER_PORT=443
  export SERVER_HOST SERVER_PORT
}

teardown_docker_sidecar() {
  if [ -n "${docker_bin:-}" ] && [ -n "${sidecar_name:-}" ]; then
    "$docker_bin" rm -f "$sidecar_name" >/dev/null 2>&1 || true
    "$docker_bin" network rm "${sidecar_network:-}" >/dev/null 2>&1 || true
  fi
}

teardown() {
  teardown_docker_sidecar
  if [ -n "${server_pid:-}" ]; then
    kill "$server_pid" 2>/dev/null || true
  fi
  if [ -n "${WORK_DIR:-}" ]; then
    rm -rf "$WORK_DIR"
  fi
}
