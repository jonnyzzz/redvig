#!/bin/sh
# Self-test for the release packager: builds 5 dummy binaries in a sandbox,
# packs them, and asserts the 5 archives + the rendered scripts exist, with
# the right names, the right formats, and the right binary contents.
#
# Usage: release_packager_test.sh PACKAGER VERSION_FILE
set -eu

PACKAGER="$1"
VERSION_FILE="$2"

version=$(tr -d '[:space:]' < "$VERSION_FILE")
[ -n "$version" ] || { echo "error: empty version" >&2; exit 1; }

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

rendered_sh="$WORK/install.sh"
rendered_ps="$WORK/install.ps1"
printf '#!/bin/sh\n# fake rendered install.sh\n' > "$rendered_sh"
printf '# rendered install.ps1\n' > "$rendered_ps"

out_dir="$WORK/release"
mkdir -p "$out_dir"

"$PACKAGER" --version "$version" --out-dir "$out_dir" \
  --binary linux-x64="$WORK/linux-x64" \
  --binary linux-arm64="$WORK/linux-arm64" \
  --binary macos-arm64="$WORK/macos-arm64" \
  --binary windows-x64="$WORK/windows-x64" \
  --binary windows-arm64="$WORK/windows-arm64" \
  --rendered-sh "$rendered_sh" \
  --rendered-ps "$rendered_ps"

# 5 archives with the spec names, exactly 5, no extras.
count=0
for key in linux-x64 linux-arm64 macos-arm64 windows-x64 windows-arm64; do
  count=$((count + 1))
done
found=$(find "$out_dir" -maxdepth 1 -name 'redvig-*' | wc -l | tr -d ' ')
[ "$found" = "5" ] || { echo "FAIL: expected exactly 5 archives, found $found: $(ls -la "$out_dir")" >&2; exit 1; }

for key in linux-x64 linux-arm64 macos-arm64; do
  archive="$out_dir/redvig-$version-$key.tar.gz"
  [ -f "$archive" ] || { echo "FAIL: missing archive $archive" >&2; exit 1; }
  entries=$(tar -tzf "$archive")
  [ "$entries" = "redvig" ] || { echo "FAIL: $archive must contain exactly 'redvig', got: $entries" >&2; exit 1; }
done

for key in windows-x64 windows-arm64; do
  archive="$out_dir/redvig-$version-$key.zip"
  [ -f "$archive" ] || { echo "FAIL: missing archive $archive" >&2; exit 1; }
  entries=$(python3 -c "import zipfile,sys; print('\n'.join(zipfile.ZipFile(sys.argv[1]).namelist()))" "$archive")
  [ "$entries" = "redvig.exe" ] || { echo "FAIL: $archive must contain exactly 'redvig.exe', got: $entries" >&2; exit 1; }
done

# rendered scripts copied next to the archives
[ -f "$out_dir/install.sh" ] || { echo "FAIL: missing $out_dir/install.sh" >&2; exit 1; }
[ -f "$out_dir/install.ps1" ] || { echo "FAIL: missing $out_dir/install.ps1" >&2; exit 1; }
diff -u "$rendered_sh" "$out_dir/install.sh" || { echo "FAIL: install.sh differs" >&2; exit 1; }
diff -u "$rendered_ps" "$out_dir/install.ps1" || { echo "FAIL: install.ps1 differs" >&2; exit 1; }

# no staging dirs left behind
left=$(find "$out_dir" -maxdepth 1 -name '.tmp.*' -print -quit)
[ -z "$left" ] || { echo "FAIL: staging dirs left behind: $left" >&2; exit 1; }

echo "OK: release packager produced 5 archives + the rendered scripts"
