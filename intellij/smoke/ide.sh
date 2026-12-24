#!/bin/sh
# Prints the IntelliJ IDEA to test with, as version=, url=, and sha256= lines.
#
# Usage: ide.sh NAME
# NAME is a name in ides.txt, or `newest`: the newest release in JetBrains' feed.
set -eu

if [ "$1" = newest ]; then
  feed='https://data.services.jetbrains.com/products/releases?code=IIU&latest=true&type=release'
  release=$(curl -fsSL --retry 5 "$feed" |
    jq -r '.IIU[0] | "\(.version) \(.downloads.linux.link) \(.downloads.linux.checksumLink)"')
  checksum=$(curl -fsSL --retry 5 "${release##* }")
  ide="${release% *} ${checksum%% *}"
else
  ide=$(sed -n "s/^$1 //p" "$(dirname "$0")/ides.txt")
fi

# The feed is not ours, and the values go into a workflow: print them only when they look right.
url='https://download\.jetbrains\.com/idea/[A-Za-z0-9._-]+\.tar\.gz'
lines=$(echo "$ide" | sed -En "s#^([0-9.]+) ($url) ([0-9a-f]{64})\$#version=\1\nurl=\2\nsha256=\3#p")
[ -n "$lines" ] || { echo "ide.sh: no usable release for '$1': $ide" >&2; exit 1; }
echo "$lines"
