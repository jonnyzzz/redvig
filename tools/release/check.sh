#!/bin/sh
# The check before a deploy (specs/distribution/release-process.md): the published archives match the
# committed module table, and the signatures verify with this release and with the previous one.
#
# Usage: check.sh INSTALLGEN SITE_DIR      (Linux x64, full Git history, network)
set -eu

installgen=$1 site=$2
root=$(cd "$(dirname "$0")/../.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

if [ ! -f "$root/dist/install/release/version.txt" ]; then
  echo "no release yet: nothing to check"
  exit 0
fi

# fetch TABLE DIR [PLATFORM]: downloads the archives of a table and checks size and SHA-256.
fetch() {
  mkdir -p "$2"
  python3 - "$1" "${3:-}" > "$work/list" <<'PY'
import json, sys
for key, rows in json.load(open(sys.argv[1]))["platforms"].items():
    for r in rows:
        if sys.argv[2] in ("", key):
            print(r["url"], r["sha256"], r["size"])
PY
  while read -r url sha size; do
    file="$2/${url##*/}"
    curl -fsSL --proto '=https' --retry 5 --max-time 300 -o "$file" "$url"
    echo "$sha  $file" | sha256sum -c -
    [ "$(wc -c < "$file")" -eq "$size" ] || { echo "FAIL: wrong size: $url" >&2; exit 1; }
  done < "$work/list"
}

# verify DIR: both published signatures, with the Linux x64 core in DIR.
verify() {
  mkdir "$1/core"
  tar -xzf "$1"/redvig-*-linux-x64.tar.gz -C "$1/core"
  for script in install.sh install.ps1; do
    id=$("$1/core/redvig" verify-script "$site/$script")
    grep -qx "$script $id" "$root/dist/install/release/script-ids.txt" || { echo "FAIL: $script ID" >&2; exit 1; }
    echo "OK: $script verifies with $("$1/core/redvig" --version)"
  done
}

fetch "$root/dist/install/modules.json" "$work/new"
"$installgen" validate --modules "$root/dist/install/modules.json" --archives-dir "$work/new" --licenses-dir "$root/licenses"

version=$(tr -d '[:space:]' < "$root/dist/install/release/version.txt")
is() {
  mkdir "$work/new/$1"
  case "$1" in
    windows-*) unzip -q "$work/new/redvig-$version-$1.zip" -d "$work/new/$1"; bin=redvig.exe ;;
    *) tar -xzf "$work/new/redvig-$version-$1.tar.gz" -C "$work/new/$1"; bin=redvig ;;
  esac
  file -b "$work/new/$1/$bin" | grep -Eq "$2" || { echo "FAIL: $1 is $(file -b "$work/new/$1/$bin")" >&2; exit 1; }
  test -s "$work/new/$1/THIRD-PARTY-NOTICES.txt" || { echo "FAIL: $1 has no notices" >&2; exit 1; }
}
is linux-x64 'ELF.*x86-64.*static'
is linux-arm64 'ELF.*aarch64.*static'
is macos-arm64 'Mach-O.*arm64'
is windows-x64 'PE32\+.*x86-64'
is windows-arm64 'PE32\+.*(Aarch64|ARM64)'
[ "$("$work/new/linux-x64/redvig" --version)" = "$version" ] || { echo "FAIL: the core has another version" >&2; exit 1; }
verify "$work/new"

# Installations in the field run the previous release: it must accept these scripts too.
previous=$(git -C "$root" log --format=%H -- dist/install/release/version.txt | sed -n 2p)
if [ -n "$previous" ]; then
  git -C "$root" show "$previous:dist/install/modules.json" > "$work/previous.json"
  fetch "$work/previous.json" "$work/old" linux-x64
  verify "$work/old"
else
  echo "first release: no previous release to verify with"
fi
