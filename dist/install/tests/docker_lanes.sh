#!/bin/sh
# Docker lanes: run the install one-liner (curl ... | sh) inside the distro
# containers. The musl static core, served over an HTTPS side-car that runs
# inside the same docker network (the host side-car cannot be reached from
# containers, which run inside Docker Desktop's VM on macOS). The per-run test
# CA is copied into each container (no host paths are bind-mounted); the
# container's trust store is updated in-container before the one-liner runs,
# so the lane images stay cacheable across runs and never bake in a stale CA.
#
# Usage: docker_lanes.sh INSTALLGEN REDVIG_MUSL VERSION_FILE TEMPLATE_SH TEMPLATE_PS
set -eu

. "$(dirname "$0")/fixture-env.sh"

INSTALLGEN="$1"
REDVIG="$2"
VERSION_FILE="$3"
TEMPLATE_SH="$4"
TEMPLATE_PS="$5"

version=$(tr -d '[:space:]' < "$VERSION_FILE")
[ -n "$version" ] || { echo "error: empty version" >&2; exit 1; }

case "$(uname -m)" in
  x86_64|amd64)  arch=x64 ;;
  arm64|aarch64) arch=arm64 ;;
  *) echo "error: cannot map host arch $(uname -m)" >&2; exit 1 ;;
esac
platform="linux-$arch"

# Docker discovery: same pattern as cli/tests/docker_install.sh.
docker=
for candidate in docker /opt/homebrew/bin/docker /usr/local/bin/docker /usr/bin/docker; do
  if command -v "$candidate" >/dev/null 2>&1; then docker="$(command -v "$candidate")"; break; fi
done
if [ -z "$docker" ]; then
  echo "error: cannot find docker" >&2
  exit 1
fi
# Build the fixture archive, then render the scripts with the baked URLs
# pointing at the side-car. The side-car name is deterministic from the test
# PID (set by setup_work), so the URLs can be rendered before the side-car
# starts; the side-car then copies the whole fixtures dir (including the
# rendered install.sh) into the container in one shot.
setup_work "$INSTALLGEN" "$REDVIG" "$version" "$TEMPLATE_SH" "$TEMPLATE_PS" "$platform"
SERVER_HOST="$sidecar_name"
SERVER_PORT=443
render_fixtures
script_id="$("$INSTALLGEN" script-id "$WORK_DIR/install.sh")"
cp "$WORK_DIR/install.sh" "$WORK_DIR/fixtures/install.sh"
start_docker_sidecar "$docker"

lane_cids=
cleanup_lanes() {
  for cid in $lane_cids; do
    "$docker" rm -f "$cid" >/dev/null 2>&1 || true
  done
  lane_cids=
}
lane_forget() {
  new_cids=
  for c in $lane_cids; do
    [ "$c" = "$1" ] && continue
    new_cids="$new_cids $c"
  done
  lane_cids="${new_cids# }"
}
trap 'cleanup_lanes; teardown' EXIT

image_for() {
  case "$1" in
    ubuntu)  echo 'ubuntu:24.04@sha256:562111b88caa79c71391c0c4d3c2114a7d5c35915c20561fd893cb1e07929e6b' ;;
    debian)  echo 'debian:stable-slim@sha256:a64d9dbf633e2a2503afac76be521dc25d9b5765150b30d31a3914d4ae969cab' ;;
    fedora)  echo 'fedora:latest@sha256:a7d72ba2745b100a3351087472e5ee7b2450af7cf331e7673007e3817612839c' ;;
    alpine)  echo 'alpine:3@sha256:69447917796609cfd4bc55d0e4989e311549510ca3c5ee4eb768e25dce5f78bc' ;;
    *) echo "error: unknown lane $1" >&2; exit 1 ;;
  esac
}

tool_install() {
  case "$1" in
    ubuntu|debian)
      echo 'apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq curl ca-certificates' ;;
    fedora)
      echo 'dnf install -y curl ca-certificates' ;;
    alpine)
      echo 'apk add --no-cache ca-certificates' ;;
  esac
}

# The in-container trust-update command for the per-run CA (the CA is copied
# at /tmp/test-ca.crt into every container). Prints "<dest> <update cmd>".
trust_setup() {
  case "$1" in
    alpine)
      echo '/usr/local/share/ca-certificates/test-ca.crt update-ca-certificates' ;;
    fedora)
      echo '/etc/pki/ca-trust/source/anchors/test-ca.crt update-ca-trust' ;;
    *)
      echo '/usr/local/share/ca-certificates/test-ca.crt update-ca-certificates' ;;
  esac
}

echo "--- building lane images (cached) ---"
for distro in ubuntu debian fedora alpine; do
  if [ "$distro" = alpine ]; then
    tag="redvig-install-lane-alpine-wget"
  else
    tag="redvig-install-lane-$distro"
  fi
  if ! "$docker" image inspect "$tag" >/dev/null 2>&1; then
    build_context="$WORK_DIR/docker-build-$distro"
    mkdir -p "$build_context"
    base="$(image_for "$distro")"
    printf 'FROM %s\nRUN %s\n' "$base" "$(tool_install "$distro")" > "$build_context/Dockerfile"
    echo "building $tag from $base"
    export DOCKER_BUILDKIT=0
    "$docker" build -t "$tag" "$build_context"
  fi
done

# The one-liner inside each container. `curl | sh` is the user-facing form;
# the pipeline's exit status is the install script's (it is the last element),
# so a failed install fails the lane. The alpine lane is wget-only (BusyBox
# wget, curl absent) and asserts that curl is absent.
install_url="https://$SERVER_HOST/install.sh"

build_inner_script() {
  case "$1" in
    alpine)
      one_liner="wget -q -O /tmp/install.sh \"$install_url\" && sh /tmp/install.sh"
      no_curl='[ -z "$(command -v curl 2>/dev/null)" ] || { echo "FAIL: curl must be absent in the wget-only lane" >&2; exit 1; }'
      ;;
    *)
      one_liner="curl -fsSL \"$install_url\" | sh"
      no_curl=''
      ;;
  esac
  cat <<INNER
  set -eu
  mkdir -p "\$HOME"
  trust_dest="\$1"; trust_cmd="\$2"
  cp /tmp/test-ca.crt "\$trust_dest"
  \$trust_cmd
  $no_curl
  rc=0
  $one_liner > /tmp/install.log 2>&1 || rc=\$?
  cat /tmp/install.log
  [ "\$rc" = 0 ] || { echo "FAIL: install failed (rc=\$rc)" >&2; exit 1; }
  launcher="\$HOME/.redvig/bin/redvig"
  [ -x "\$launcher" ] || { echo "LAUNCHER MISSING" >&2; exit 1; }
  grep -q "redvig installer id: $script_id" "\$launcher" || { echo "FAIL: launcher missing the script ID" >&2; exit 1; }
  version_out="\$("\$launcher" --version)"
  [ "\$version_out" = "$version" ] || { echo "VERSION MISMATCH: \$version_out" >&2; exit 1; }
  rc=0
  $one_liner > /tmp/install2.log 2>&1 || rc=\$?
  cat /tmp/install2.log
  [ "\$rc" = 0 ] || { echo "FAIL: re-run failed (rc=\$rc)" >&2; exit 1; }
  grep -q "already installed" /tmp/install2.log || { echo "RE-RUN MISSING ALREADY-INSTALLED" >&2; exit 1; }
  # A direct \`redvig install redvig\` re-run keeps the script ID.
  rc=0
  "\$launcher" install redvig > /tmp/install3.log 2>&1 || rc=\$?
  cat /tmp/install3.log
  [ "\$rc" = 0 ] || { echo "FAIL: direct install failed (rc=\$rc)" >&2; exit 1; }
  grep -q "redvig installer id: $script_id" "\$launcher" || { echo "FAIL: launcher lost the script ID after direct install" >&2; exit 1; }
INNER
}

for distro in ubuntu debian fedora alpine; do
  echo "=== $distro ==="
  if [ "$distro" = alpine ]; then
    lane_tag="redvig-install-lane-alpine-wget"
  else
    lane_tag="redvig-install-lane-$distro"
  fi
  inner_script="$(build_inner_script "$distro")"
  trust_dest="$(trust_setup "$distro" | cut -d" " -f1)"
  trust_cmd="$(trust_setup "$distro" | cut -d" " -f2)"
  cid="$("$docker" create \
    --network "$sidecar_network" \
    -e HOME=/home/testuser \
    -e PATH=/bin:/usr/bin:/usr/local/bin:/usr/sbin \
    "$lane_tag" \
    /bin/sh -c "$inner_script" -- "$trust_dest" "$trust_cmd")"
  lane_cids="$lane_cids $cid"
  # chmod first: cp keeps the source's mode; the copy is read by the root
  # trust-update step inside the container.
  chmod 0644 "$WORK_DIR/ca.crt"
  "$docker" cp "$WORK_DIR/ca.crt" "$cid:/tmp/test-ca.crt"
  "$docker" start -a "$cid"
  "$docker" rm -f "$cid" >/dev/null
  lane_forget "$cid"
done

# -- Failure case: two installers at once, held at the publish step --
# Both installers run with a file-blocking fake mv; when both have reached the
# publish step the block is released and the publish race runs. Exactly one
# directory must contain the archive's contents (no .tmp.* inside it) and
# both installers must exit 0.
echo "=== ubuntu concurrent publish ==="
conc_script=$(cat <<INNER
  set -eu
  mkdir -p "\$HOME"
  cp /tmp/test-ca.crt /usr/local/share/ca-certificates/test-ca.crt
  update-ca-certificates >/dev/null
  mkdir -p /hold/bin
  cat > /hold/bin/mv <<'MV'
#!/bin/sh
echo "\$*" >> /hold/calls
while [ ! -f /hold/allow ]; do sleep 0.1; done
exec /bin/mv "\$@"
MV
  chmod 0755 /hold/bin/mv
  curl -fsSL "$install_url" -o /tmp/install.sh
  export HOME=/home/testuser
  export PATH=/hold/bin:/usr/bin:/bin:/usr/local/bin
  rc1=0; rc2=0
  sh /tmp/install.sh > /tmp/conc-1.log 2>&1 &
  pid1=\$!
  sh /tmp/install.sh > /tmp/conc-2.log 2>&1 &
  pid2=\$!
  n=0
  i=0
  while [ "\$i" -lt 300 ]; do
    if [ -f /hold/calls ]; then
      n=\$(wc -l < /hold/calls | tr -d ' ')
    else
      n=0
    fi
    [ "\$n" -ge 2 ] && break
    sleep 0.1
    i=\$((i + 1))
  done
  if [ "\$n" -lt 2 ]; then
    echo "FAIL: installers never reached the publish step" >&2
    cat /tmp/conc-1.log /tmp/conc-2.log
    exit 1
  fi
  touch /hold/allow
  wait \$pid1 || rc1=\$?
  wait \$pid2 || rc2=\$?
  [ "\$rc1" = 0 ] || { echo "FAIL: first concurrent installer failed (rc=\$rc1)" >&2; cat /tmp/conc-1.log; exit 1; }
  [ "\$rc2" = 0 ] || { echo "FAIL: second concurrent installer failed (rc=\$rc2)" >&2; cat /tmp/conc-2.log; exit 1; }
  binaries="\$HOME/.redvig/binaries"
  dirs=\$(find "\$binaries" -maxdepth 1 -mindepth 1 -type d -name 'redvig-*' | wc -l | tr -d ' ')
  [ "\$dirs" = 1 ] || { echo "FAIL: expected one module dir, found \$dirs: \$(ls -a \$binaries)" >&2; exit 1; }
  tmp=\$(find "\$binaries" -name '.tmp.*' -print -quit)
  [ -z "\$tmp" ] || { echo "FAIL: staging dirs left behind: \$tmp" >&2; exit 1; }
  if ! grep -q "another install finished first" /tmp/conc-1.log /tmp/conc-2.log; then
    echo "FAIL: no installer logged the lost race" >&2
    echo "--- conc-1:" >&2; cat /tmp/conc-1.log >&2
    echo "--- conc-2:" >&2; cat /tmp/conc-2.log >&2
    exit 1
  fi
  winner=\$(find "\$binaries" -maxdepth 1 -mindepth 1 -type d -name 'redvig-*' | head -1)
  [ -x "\$winner/redvig" ] || { echo "FAIL: winner dir \$winner lacks the executable core" >&2; exit 1; }
INNER
)
conc_cid="$("$docker" create \
  --network "$sidecar_network" \
  -e HOME=/home/testuser \
  -e PATH=/bin:/usr/bin:/usr/local/bin:/usr/sbin \
  "redvig-install-lane-ubuntu" \
  /bin/sh -c "$conc_script")"
lane_cids="$lane_cids $conc_cid"
chmod 0644 "$WORK_DIR/ca.crt"
"$docker" cp "$WORK_DIR/ca.crt" "$conc_cid:/tmp/test-ca.crt"
"$docker" start -a "$conc_cid"
"$docker" rm -f "$conc_cid" >/dev/null
lane_forget "$conc_cid"

teardown
echo "OK: docker lanes passed (ubuntu, debian, fedora, musl-alpine wget) + concurrent publish race"
