#!/bin/bash
# Verify that a musl-built redvig binary is statically linked and runs on
# stock Linux distributions (alpine/musl, debian, fedora).
#
# The binary is mounted read-only into the container; the container only runs
# `/redvig --version`. The docker platform ("linux/amd64" or "linux/arm64")
# is picked from the ELF header of the binary.
#
# Usage: docker_static_check.sh <binary>
#
# Run under Bazel (host sandbox scrubs the environment) with:
#   ./bazelw test //cli:docker_static_check --test_tag_filters=requires-docker --test_env=HOME=$HOME
# The HOME passthrough lets the docker CLI find ~/.docker/config.json, which is
# what Docker Desktop uses on macOS/Windows; DOCKER_HOST/DOCKER_CONTEXT are
# honored as set.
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
# contain symlinks into the sandbox execroot (the `file` and `docker` commands
# below must see the actual ELF binary, not the symlink). Plain `readlink`
# is POSIX enough for Linux and macOS.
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

echo "binary: $bin"
echo "file:   $file_out"
echo "platform: $platform"

for image in alpine:3 debian:stable-slim fedora:latest; do
  echo "--- $image ---"
  "$docker" run --rm --platform "$platform" -v "$bin:/redvig:ro" "$image" /redvig --version
done
