#!/bin/sh
# Self-test for the release packager: builds 5 dummy binaries in a sandbox,
# packs them, and asserts the 5 core archives carry the binary, LICENSE, NOTICE, and THIRD-PARTY-NOTICES.txt,
# the rendered scripts land next to the archives, and THIRD-PARTY-NOTICES.txt
# mentions the bundled and derived-source components (and not build-tool ones).
#
# Usage: release_packager_test.sh PACKAGER VERSION_FILE LICENSE_FILE
set -eu

PACKAGER="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
VERSION_FILE="$2"
# Bazel expands $(locations //licenses:licenses) into one argument per
# license file; the first one's directory is the licenses dir.
LICENSE_FILE="$3"

version=$(tr -d '[:space:]' < "$VERSION_FILE")
[ -n "$version" ] || { echo "error: empty version" >&2; exit 1; }

LICENSE_FILE="$(cd "$(dirname "$LICENSE_FILE")" && pwd -P)/$(basename "$LICENSE_FILE")"
licenses_dir=$(dirname "$LICENSE_FILE")
[ -d "$licenses_dir" ] || { echo "error: licenses dir not found: $licenses_dir" >&2; exit 1; }

WORK="$(mktemp -d /tmp/redvig-release-test.XXXXXX)"
trap 'rm -rf "$WORK"' EXIT

mkbin() {
  name="$1"
  out="$2"
  printf '#!/bin/sh\n# fake binary (%s)\n' "$name" > "$out"
  chmod 0755 "$out"
}

mkbin linux-x64    "$WORK/linux-x64"
mkbin linux-arm64  "$WORK/linux-arm64"
mkbin macos-arm64  "$WORK/macos-arm64"
mkbin windows-x64  "$WORK/windows-x64"
mkbin windows-arm64 "$WORK/windows-arm64"

mkdir -p "$WORK/ide/redvig/lib"
echo plugin > "$WORK/ide/redvig/lib/redvig.jar"
echo runtime > "$WORK/ide/redvig-runtime.jar"
(cd "$WORK/ide" && zip -q "$WORK/module.zip" redvig/lib/redvig.jar redvig-runtime.jar)

rendered_sh="$WORK/install.sh"
rendered_ps="$WORK/install.ps1"
printf '#!/bin/sh\n# fake rendered install.sh\n' > "$rendered_sh"
printf '# rendered install.ps1\n' > "$rendered_ps"

# A path with a space, below the current directory, and a umask that hides new files from others.
out_dir="$WORK/the release"
cd "$WORK"
umask 077

"$PACKAGER" --version "$version" --out-dir "the release" --licenses-dir "$licenses_dir" \
  --binary linux-x64="$WORK/linux-x64" \
  --binary linux-arm64="$WORK/linux-arm64" \
  --binary macos-arm64="$WORK/macos-arm64" \
  --binary windows-x64="$WORK/windows-x64" \
  --binary windows-arm64="$WORK/windows-arm64" \
  --intellij "$WORK/module.zip" \
  --rendered-sh "$rendered_sh" \
  --rendered-ps "$rendered_ps"

# 5 core archives, and the IDE module twice.
found=$(find "$out_dir" -maxdepth 1 -name 'redvig-*' | wc -l | tr -d ' ')
[ "$found" = "7" ] || { echo "FAIL: expected exactly 7 archives, found $found: $(ls -la "$out_dir")" >&2; exit 1; }

for key in linux-x64 linux-arm64 macos-arm64; do
  archive="$out_dir/redvig-$version-$key.tar.gz"
  [ -f "$archive" ] || { echo "FAIL: missing archive $archive" >&2; exit 1; }
  entries=$(tar -tzf "$archive" | sort)
  expected=$(printf 'LICENSE\nNOTICE\nTHIRD-PARTY-NOTICES.txt\nredvig' | sort)
  [ "$entries" = "$expected" ] || { echo "FAIL: $archive must contain 'redvig' and the license files, got: $entries" >&2; exit 1; }
done

for key in windows-x64 windows-arm64; do
  archive="$out_dir/redvig-$version-$key.zip"
  [ -f "$archive" ] || { echo "FAIL: missing archive $archive" >&2; exit 1; }
  entries=$(python3 -c "import zipfile,sys; print('\n'.join(zipfile.ZipFile(sys.argv[1]).namelist()))" "$archive" | sort)
  expected=$(printf 'LICENSE\nNOTICE\nTHIRD-PARTY-NOTICES.txt\nredvig.exe' | sort)
  [ "$entries" = "$expected" ] || { echo "FAIL: $archive must contain 'redvig.exe' and the license files, got: $entries" >&2; exit 1; }
done

expected=$(printf 'LICENSE\nNOTICE\nTHIRD-PARTY-NOTICES.txt\nredvig-runtime.jar\nredvig/lib/redvig.jar' | sort)
entries=$(tar -tzf "$out_dir/redvig-intellij-$version.tar.gz" | sort)
[ "$entries" = "$expected" ] || { echo "FAIL: the IDE module .tar.gz has: $entries" >&2; exit 1; }
entries=$(python3 -c "import zipfile,sys; print('\n'.join(zipfile.ZipFile(sys.argv[1]).namelist()))" "$out_dir/redvig-intellij-$version.zip" | sort)
[ "$entries" = "$expected" ] || { echo "FAIL: the IDE module .zip has: $entries" >&2; exit 1; }

for archive in "$out_dir"/redvig-*; do
  modes=$(python3 -c "
import sys, tarfile, zipfile
name = sys.argv[1]
if name.endswith('.zip'):
    files = {i.filename: i.external_attr >> 16 for i in zipfile.ZipFile(name).infolist()}
else:
    files = {i.name: i.mode for i in tarfile.open(name)}
print(*(oct(files[n] & 0o777) for n in ('LICENSE', 'NOTICE', 'THIRD-PARTY-NOTICES.txt')))" "$archive")
  [ "$modes" = "0o644 0o644 0o644" ] || { echo "FAIL: the license files in $archive have the modes $modes" >&2; exit 1; }
done

# rendered scripts copied next to the archives
[ -f "$out_dir/install.sh" ] || { echo "FAIL: missing $out_dir/install.sh" >&2; exit 1; }
[ -f "$out_dir/install.ps1" ] || { echo "FAIL: missing $out_dir/install.ps1" >&2; exit 1; }
diff -u "$rendered_sh" "$out_dir/install.sh" || { echo "FAIL: install.sh differs" >&2; exit 1; }
diff -u "$rendered_ps" "$out_dir/install.ps1" || { echo "FAIL: install.ps1 differs" >&2; exit 1; }

# THIRD-PARTY-NOTICES.txt: bundled + derived-source components present with full
# license text, build-tool-only components absent.
notices="$out_dir/THIRD-PARTY-NOTICES.txt"
[ -f "$notices" ] || { echo "FAIL: missing $notices" >&2; exit 1; }
for needle in mcp-steroid musl serde_json Rust itoa memchr ryu serde serde_core serde_derive LLVM; do
  grep -qi "$needle" "$notices" || { echo "FAIL: THIRD-PARTY-NOTICES.txt missing '$needle'" >&2; exit 1; }
done
grep -q "Apache License" "$notices" || { echo "FAIL: THIRD-PARTY-NOTICES.txt has no full license text" >&2; exit 1; }
for needle in hugo rules_rust bazelisk Bazel rules_shell setup-bazel runfiles syn quote proc-macro2 unicode-ident toolchains_musl; do
  if grep -qi "^$needle " "$notices"; then
    echo "FAIL: THIRD-PARTY-NOTICES.txt must not carry build-tool-only components (found '$needle')" >&2; exit 1
  fi
done

# the notices inside an archive match the generated file
archive="$out_dir/redvig-$version-linux-x64.tar.gz"
tmp="$(mktemp -d)"
tar -xzf "$archive" -C "$tmp"
diff -u "$notices" "$tmp/THIRD-PARTY-NOTICES.txt" || { echo "FAIL: archived notices differ from generated file" >&2; rm -rf "$tmp"; exit 1; }
rm -rf "$tmp"

# no staging dirs left behind
left=$(find "$out_dir" -maxdepth 1 -name '.tmp.*' -print -quit)
[ -z "$left" ] || { echo "FAIL: staging dirs left behind: $left" >&2; exit 1; }

echo "OK: release packager produced 7 archives + THIRD-PARTY-NOTICES.txt + the rendered scripts"
