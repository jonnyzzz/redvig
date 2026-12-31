#!/usr/bin/env bash
# Writes user.bazelrc (git-ignored) for the remote cache. With BUILDFETCH_TOKEN, builds also upload their results;
# without it, as in a pull request from a fork, they only read. The release workflow does not run this.
set -euo pipefail
cd "$(dirname "$0")/.."
if [ -e user.bazelrc ]; then echo "user.bazelrc is there already: not changed" >&2; exit 1; fi
umask 077
if [ -n "${BUILDFETCH_TOKEN:-}" ]; then
  cat > user.bazelrc <<EOF
common --config=cache
common --remote_cache_header=Authorization='Bearer $BUILDFETCH_TOKEN'
common --remote_upload_local_results=true
EOF
else
  echo 'common --config=cache-read' > user.bazelrc
fi
