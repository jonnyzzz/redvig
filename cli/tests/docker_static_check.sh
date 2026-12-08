#!/bin/bash
# Verify that a musl-built redvig binary is statically linked and runs on
# stock Linux distributions (alpine/musl, debian, fedora).
#
# Nothing is bind-mounted into the containers: the binary is copied in with
# `docker cp` (into a mktemp copy, made 0755 first, since cp keeps the
# source's mode), then the container is started attached to its stdio.
# The docker platform ("linux/amd64" or "linux/arm64") is picked from the ELF
# header of the binary.
#
# Usage: docker_static_check.sh <binary>
#
# Run under Bazel with:
#   ./bazelw test //cli:docker_static_check --test_tag_filters=requires-docker
# .bazelrc passes the caller's DOCKER_HOST through to the test when set.
# On Linux/CI the default /var/run/docker.sock works; with Docker Desktop on
# macOS either enable "Allow the default Docker socket" or export
# DOCKER_HOST=unix://$HOME/.docker/run/docker.sock first. No Docker file
# sharing is needed.
set -euo pipefail

# The Bazel test sandbox uses a fixed PATH, so locate docker explicitly.
docker=
for candidate in docker /opt/homebrew/bin/docker /usr/local/bin/docker /usr/bin/docker; do
  if command -v "$candidate" >/dev/null 2>&1; then docker="$(command -v "$candidate")"; break; fi
done
if [ -z "$docker" ]; then
  echo "error: cannot find docker" >&2
  exit 1
fi

bin="$1"
# Resolve to a real absolute path: the test's runfiles may be relative and
# contain symlinks into the sandbox execroot (the `file` command below must
# see the actual ELF binary, not the symlink). Plain `readlink` is POSIX
# enough for Linux and macOS.
bin="$(cd "$(dirname "$bin")" && pwd -P)/$(basename "$bin")"
while [ -L "$bin" ]; do
  dir="$(cd "$(dirname "$bin")" && pwd -P)"
  target="$(readlink "$bin")"
  case "$target" in
    /*) bin="$target" ;;
    *) bin="$dir/$target" ;;
  esac
done

file_out="$(file -L "$bin")"
case "$file_out" in
  *aarch64*|*arm64*) platform="linux/arm64" ;;
  *x86-64*|*x86_64*) platform="linux/amd64" ;;
  *) echo "error: cannot determine architecture of $bin: $file_out" >&2; exit 1 ;;
esac

case "$file_out" in
  *"statically linked"*|*"static-pie linked"*) ;;
  *) echo "error: $bin is not statically linked: $file_out" >&2; exit 1 ;;
esac

# docker cp needs a plain file (no symlinks), so copy the binary to a mktemp
# file and make it executable; cp into the container keeps the mode (and
# root as owner).
tmp_bin="$(mktemp "${TMPDIR:-/tmp}/redvig-static-check.XXXXXX")"
cp -L "$bin" "$tmp_bin"
chmod 0755 "$tmp_bin"

cids=()
cleanup() {
  trap - EXIT
  rm -f "$tmp_bin"
  for cid in "${cids[@]:-}"; do
    if [ -n "$cid" ]; then "$docker" rm -f "$cid" >/dev/null 2>&1 || true; fi
  done
}
trap cleanup EXIT

echo "binary: $tmp_bin"
echo "file:   $file_out"
echo "platform: $platform"

for image in alpine:3 debian:stable-slim fedora:latest; do
  echo "--- $image ---"
  cid="$("$docker" create --platform "$platform" "$image" /redvig --version)"
  cids+=("$cid")
  "$docker" cp "$tmp_bin" "$cid:/redvig"
  "$docker" start -a "$cid"
  "$docker" rm -f "$cid" >/dev/null
  cids=()
done
