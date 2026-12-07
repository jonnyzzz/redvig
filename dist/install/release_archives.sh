#!/bin/sh
# Package the CI-built binaries into the release archives named per the specs.
#
# Archive names: redvig-<version>-<platform>.tar.gz (linux-*, macos-arm64) and
# redvig-<version>-<platform>.zip (windows-*), each holding the binary at the
# archive root (redvig / redvig.exe). The rendered install scripts (produced by
# the install_scripts rule) are copied next to the archives — the release
# directory carries both.
#
# Usage: release_archives.sh --version <v> --out-dir <dir>
#        --binary <platform>=<binary path>      (exactly 5, one per platform)
#        --rendered-sh <path> --rendered-ps <path>
set -eu

version=
out_dir=
rendered_sh=
rendered_ps=
binaries=

while [ $# -gt 0 ]; do
  case "$1" in
    --version)     version="$2"; shift 2 ;;
    --out-dir)     out_dir="$2"; shift 2 ;;
    --binary)      binaries="$binaries$2
"; shift 2 ;;
    --rendered-sh) rendered_sh="$2"; shift 2 ;;
    --rendered-ps) rendered_ps="$2"; shift 2 ;;
    *) echo "error: unknown argument: $1" >&2; exit 1 ;;
  esac
done

[ -n "$version" ] || { echo "error: --version is required" >&2; exit 1; }
[ -n "$out_dir" ] || { echo "error: --out-dir is required" >&2; exit 1; }
[ -n "$rendered_sh" ] || { echo "error: --rendered-sh is required" >&2; exit 1; }
[ -n "$rendered_ps" ] || { echo "error: --rendered-ps is required" >&2; exit 1; }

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

  out_archive="$out_dir/redvig-$version-$key.$out_ext"
  if [ "$out_ext" = zip ]; then
    (cd "$staging" && zip -q "$out_archive" "$inner_name")
  elif tar --version 2>&1 | grep -q 'bsdtar'; then
    tar -czf "$out_archive" -C "$staging" --no-xattrs --no-mac-metadata "$inner_name"
  else
    tar -czf "$out_archive" -C "$staging" "$inner_name"
  fi
  rm -rf "$staging"
  echo "packed: $out_archive"
done

cp "$rendered_sh" "$out_dir/install.sh"
cp "$rendered_ps" "$out_dir/install.ps1"
echo "packed: $out_dir/install.sh"
echo "packed: $out_dir/install.ps1"
