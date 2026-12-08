#!/bin/sh
# Verify the install lane inside stock Linux containers.
#
# Usage: docker_install.sh <binary> <expected-version-file> <inner-shell-script>
#
# Nothing is bind-mounted into the containers: the binary, the expected
# version file and the inner-shell script are copied in with `docker cp`
# (the binary is copied to a mktemp copy, made 0755 first, since cp keeps
# the source's mode and the container user needs read+exec), then the
# container is started attached to its stdio. For each image, a non-root
# user is created (root phase), then `redvig install redvig` runs as that
# user with bash, zsh and sh; a fresh login shell finds `redvig --version`
# (bash/zsh), and the printed export line works (sh — no file is edited
# for sh).
#
# Run under Bazel with:
#   ./bazelw test //cli:docker_install --test_tag_filters=requires-docker
# .bazelrc passes the caller's DOCKER_HOST through to the test when set.
# On Linux/CI the default /var/run/docker.sock works; with Docker Desktop on
# macOS either enable "Allow the default Docker socket" or export
# DOCKER_HOST=unix://$HOME/.docker/run/docker.sock first. No Docker file
# sharing is needed.
set -eu

bin="$1"
version_file="$2"
inner_shell="$3"
bin="$(cd "$(dirname "$bin")" && pwd -P)/$(basename "$bin")"
version_file="$(cd "$(dirname "$version_file")" && pwd -P)/$(basename "$version_file")"
inner_shell="$(cd "$(dirname "$inner_shell")" && pwd -P)/$(basename "$inner_shell")"

# Docker lives in the test sandbox; locate it like docker_static_check.sh does.
docker=
for candidate in docker /opt/homebrew/bin/docker /usr/local/bin/docker /usr/bin/docker; do
  if command -v "$candidate" >/dev/null 2>&1; then docker="$(command -v "$candidate")"; break; fi
done
if [ -z "$docker" ]; then
  echo "error: cannot find docker" >&2
  exit 1
fi

# Copy the binary to an absolute, world-readable path: cp keeps the mode,
# and the container user needs read+exec.
tmpdir="$(mktemp -d)"
tmp_bin="$tmpdir/redvig"
cp "$bin" "$tmp_bin"
chmod 0755 "$tmp_bin"
# docker cp copies a symlink as a symlink, and the runfiles paths the caller
# passes are symlinks into the test sandbox — real copies, not links, go in.
tmp_version="$tmpdir/expected_version"
cp "$version_file" "$tmp_version"
tmp_inner="$tmpdir/inner-shell.sh"
cp "$inner_shell" "$tmp_inner"

cids=()
cleanup() {
  trap - EXIT
  rm -rf "$tmpdir"
  for cid in "${cids[@]:-}"; do
    if [ -n "$cid" ]; then "$docker" rm -f "$cid" >/dev/null 2>&1 || true; fi
  done
}
trap cleanup EXIT

# Pinned by digest: the lanes are reproducible and fail fast on an
# unchallenged upstream change. Lane tags are local (redvig-lane-*).
image_for() {
  case "$1" in
    ubuntu)  echo 'ubuntu:24.04@sha256:562111b88caa79c71391c0c4d3c2114a7d5c35915c20561fd893cb1e07929e6b' ;;
    debian)  echo 'debian:stable-slim@sha256:a64d9dbf633e2a2503afac76be521dc25d9b5765150b30d31a3914d4ae969cab' ;;
    fedora)  echo 'fedora:latest@sha256:a7d72ba2745b100a3351087472e5ee7b2450af7cf331e7673007e3817612839c' ;;
    alpine)  echo 'alpine:3@sha256:69447917796609cfd4bc55d0e4989e311549510ca3c5ee4eb768e25dce5f78bc' ;;
  esac
}

echo "--- building the lane images (cached) ---"
for image in ubuntu:24.04 debian:stable-slim fedora:latest alpine:3; do
  tag="redvig-lane-$(echo "$image" | tr '/:' '--')"
  if ! "$docker" image inspect "$tag" >/dev/null 2>&1; then
    base="$(image_for "${image%%:*}")"
    echo "building $tag from $base"
    # Legacy builder: the buildkit activity file is not writable inside the
    # Bazel test sandbox (and it is not needed for one layer).
    export DOCKER_BUILDKIT=0
    case "$image" in
      *alpine*)
        docker_build='apk add --no-cache zsh bash && adduser -D -s /bin/sh testuser'
        ;;
      *fedora*)
        docker_build='dnf install -y zsh && useradd -m -s /bin/sh testuser'
        ;;
      *)
        docker_build='apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq zsh && useradd -m -s /bin/sh testuser'
        ;;
    esac
    printf 'FROM %s\nRUN %s\n' "$base" "$docker_build" \
      | "$docker" build -q -t "$tag" -
  fi
done

for image in ubuntu:24.04 debian:stable-slim fedora:latest alpine:3; do
  tag="redvig-lane-$(echo "$image" | tr '/:' '--')"
  echo "=== $image ==="
  for shell in /bin/bash /bin/zsh /bin/sh; do
    cid="$("$docker" create --user testuser \
      -e HOME=/home/testuser \
      -e SHELL="$shell" \
      -e PATH=/bin:/usr/bin \
      -e REDVIG_MODULES=redvig \
      -e REDVIG_MODULE_REDVIG=/redvig \
      "$tag" /bin/sh /inner-shell.sh /expected_version)"
    cids+=("$cid")
    "$docker" cp "$tmp_bin" "$cid:/redvig"
    "$docker" cp "$tmp_version" "$cid:/expected_version"
    "$docker" cp "$tmp_inner" "$cid:/inner-shell.sh"
    "$docker" start -a "$cid"
    "$docker" rm -f "$cid" >/dev/null
    cids=()
  done
done

echo "install lane OK"
