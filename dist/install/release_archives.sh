#!/bin/sh
# Package the CI-built binaries into the release archives named per the specs.
#
# Archive names: redvig-<version>-<platform>.tar.gz (linux-*, macos-arm64) and
# redvig-<version>-<platform>.zip (windows-*). Each archive holds the binary at
# the archive root (redvig / redvig.exe) plus our LICENSE and NOTICE, and
# THIRD-PARTY-NOTICES.txt, generated from the /licenses files
# (specs/distribution/licenses.md and specs/distribution/release-process.md
# step 2). The rendered install scripts
# (produced by the install_scripts rule) are copied next to the archives — the
# release directory carries both.
#
# The IDE module (//intellij:module) is the same for every platform:
# redvig-intellij-<version>.tar.gz, and .zip for Windows.
#
# Usage: release_archives.sh --version <v> --out-dir <dir> --licenses-dir <dir>
#        --intellij <module zip>
#        --binary <platform>=<binary path>      (exactly 5, one per platform)
#        [--rendered-sh <path> --rendered-ps <path>]
set -eu

root=$(cd "$(dirname "$0")/../.." && pwd)
version=
out_dir=
licenses_dir=
rendered_sh=
rendered_ps=
binaries=
intellij=

while [ $# -gt 0 ]; do
  case "$1" in
    --version)     version="$2"; shift 2 ;;
    --out-dir)     out_dir="$2"; shift 2 ;;
    --licenses-dir) licenses_dir="$2"; shift 2 ;;
    --binary)      binaries="$binaries$2
"; shift 2 ;;
    --intellij)    intellij="$2"; shift 2 ;;
    --rendered-sh) rendered_sh="$2"; shift 2 ;;
    --rendered-ps) rendered_ps="$2"; shift 2 ;;
    *) echo "error: unknown argument: $1" >&2; exit 1 ;;
  esac
done

[ -n "$version" ] || { echo "error: --version is required" >&2; exit 1; }
[ -n "$out_dir" ] || { echo "error: --out-dir is required" >&2; exit 1; }
[ -n "$licenses_dir" ] || { echo "error: --licenses-dir is required" >&2; exit 1; }
[ -f "$intellij" ] || { echo "error: --intellij must name the module zip" >&2; exit 1; }
[ -d "$licenses_dir" ] || { echo "error: licenses dir not found: $licenses_dir" >&2; exit 1; }

bin_for() {
  key="$1"
  printf '%s' "$binaries" | while IFS= read -r line; do
    if [ "${line%%=*}" = "$key" ]; then
      printf '%s' "${line#*=}"
      break
    fi
  done
}

mkdir -p "$out_dir"
out_dir=$(cd "$out_dir" && pwd)
notices="$out_dir/THIRD-PARTY-NOTICES.txt"

# Generate THIRD-PARTY-NOTICES.txt from the bundled / downloaded /
# derived-source files in the licenses dir (specs/distribution/licenses.md).
python3 "$root/tools/licenses/notices.py" "$licenses_dir" "$notices"
[ -s "$notices" ] || { echo "error: failed to generate THIRD-PARTY-NOTICES.txt" >&2; exit 1; }

# pack DIR ARCHIVE ENTRY...
pack() {
  dir=$1 archive=$2
  shift 2
  if [ "${archive##*.}" = zip ]; then
    (cd "$dir" && zip -q "$archive" "$@")
  elif tar --version 2>&1 | grep -q 'bsdtar'; then
    tar -czf "$archive" -C "$dir" --no-xattrs --no-mac-metadata "$@"
  else
    tar -czf "$archive" -C "$dir" "$@"
  fi
}

for key in linux-x64 linux-arm64 macos-arm64 windows-x64 windows-arm64; do
  bin="$(bin_for "$key")"
  [ -n "$bin" ] || { echo "error: --binary $key=<path> is required" >&2; exit 1; }
  [ -f "$bin" ] || { echo "error: binary for $key not found: $bin" >&2; exit 1; }

  case "$key" in
    windows-*) inner_name=redvig.exe; out_ext=zip ;;
    *)         inner_name=redvig;     out_ext=tar.gz ;;
  esac

  staging="$(mktemp -d "$out_dir/.tmp.$key.XXXXXX")"
  cp "$bin" "$staging/$inner_name"
  chmod 0755 "$staging/$inner_name" 2>/dev/null || true
  cp "$root/LICENSE" "$root/NOTICE" "$notices" "$staging/"
  chmod 0644 "$staging/LICENSE" "$staging/NOTICE" "$staging/THIRD-PARTY-NOTICES.txt"

  out_archive="$out_dir/redvig-$version-$key.$out_ext"
  pack "$staging" "$out_archive" "$inner_name" LICENSE NOTICE THIRD-PARTY-NOTICES.txt
  rm -rf "$staging"
  echo "packed: $out_archive"
done

staging="$(mktemp -d "$out_dir/.tmp.intellij.XXXXXX")"
unzip -q "$intellij" -d "$staging"
cp "$root/LICENSE" "$root/NOTICE" "$notices" "$staging/"
chmod 0644 "$staging/LICENSE" "$staging/NOTICE" "$staging/THIRD-PARTY-NOTICES.txt"
for ext in tar.gz zip; do
  pack "$staging" "$out_dir/redvig-intellij-$version.$ext" redvig/lib/redvig.jar redvig-runtime.jar LICENSE NOTICE THIRD-PARTY-NOTICES.txt
done
rm -rf "$staging"
echo "packed: $out_dir/redvig-intellij-$version.{tar.gz,zip}"

# The scripts exist only after the archives are published (their hashes are in
# the scripts), so the release workflow packs without them.
if [ -n "$rendered_sh" ]; then cp "$rendered_sh" "$out_dir/install.sh"; fi
if [ -n "$rendered_ps" ]; then cp "$rendered_ps" "$out_dir/install.ps1"; fi
