#!/bin/sh
# Verify that a musl-built redvig binary is statically linked and runs on
# stock Linux distributions (alpine/musl, debian, fedora).
#
# The binary is mounted read-only into the container; the container only runs
# `/redvig --version`. The docker platform ("linux/amd64" or "linux/arm64")
# is picked from the ELF header of the binary.
#
# Usage: docker_static_check.sh <binary>
#
# In the Bazel test sandbox the environment is scrubbed; when HOME is set (via
# --test_env=HOME=$HOME on macOS, where Docker Desktop keeps its socket and
# config under $HOME) docker is re-pointed at the configured context.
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

# If the daemon is unreachable (e.g. the scrubbed Bazel test environment),
# re-point the CLI at the context from ~/.docker/config.json if there is one.
if [ -z "${DOCKER_HOST:-}" ] && [ -n "${HOME:-}" ] && [ -f "$HOME/.docker/config.json" ]; then
  if ! "$docker" version >/dev/null 2>&1; then
    context="$(sed -n 's/.*"currentContext"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$HOME/.docker/config.json")"
    if [ -n "$context" ]; then
      endpoint="$("$docker" context inspect "$context" 2>/dev/null | sed -n 's/.*"Endpoint": "\([^"]*\)".*/\1/p' | head -1)"
      case "$endpoint" in
        unix://*) export DOCKER_HOST="$endpoint" ;;
      esac
    fi
  fi
fi

bin="$1"
# Resolve to an absolute path: the test's runfiles may be relative.
bin="$(cd "$(dirname "$bin")" && pwd -P)/$(basename "$bin")"

file_out="$(file "$bin")"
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
