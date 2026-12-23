#!/bin/sh
# Bazel action: copy the built Hugo site and the rendered install scripts into
# a single output directory.
#
#   site_copy.sh SITE_DIR OUT_DIR SCRIPT...
set -eu

site_dir=$1 out_dir=$2
shift 2

rm -rf "$out_dir"
mkdir -p "$out_dir"
cp -R "$site_dir/." "$out_dir/"

for f in "$@"; do
  cp -L "$f" "$out_dir/$(basename "$f")"
done
