#!/bin/sh
# Guard: the repo's Docker-dependent tests never bind-mount host paths.
# A docker command line must not use -v <src>:<dst>, --volume, or --mount;
# files go into containers with the Docker API (create/cp/start -a) instead.
# This script is given the files to check as arguments; it exits non-zero,
# printing "file:line: logical line" for each forbidden line, when any docker
# command line uses a forbidden flag. It self-checks at the end that it really
# flags a bad sample (an inline one, not a checked file) before reporting
# clean.
#
# Usage: no_docker_mounts.sh FILE...
set -eu

if [ "$#" -eq 0 ]; then
  echo "error: no files to scan" >&2
  exit 1
fi

vol_re="(^|[[:space:]])--volume([[:space:]]|\$)"
mount_re="(^|[[:space:]])--mount([[:space:]]|\$)"
v_re="(^|[[:space:]])-v[[:space:]]*['\"]?[^[:space:]'\"]*:"

scan_file() {
  file=$1
  # Fold backslash-continued lines into logical lines; print one line per
  # forbidden docker command line. `line` and `orig` are the logical line and
  # its first source line number.
  awk -v vol_re="$vol_re" -v mount_re="$mount_re" -v v_re="$v_re" '
    {
      orig = NR
      line = $0
      while (line ~ /\\[[:space:]]*$/) {
        sub(/[[:space:]]*\\[[:space:]]*$/, "", line)
        if ((getline nextval) <= 0) break
        line = line " " nextval
      }
      if (index(tolower(line), "docker") == 0) next
      if (match(line, vol_re) || match(line, mount_re) || match(line, v_re))
        printf "%s:%d: %s\n", FILENAME, orig, line
    }
  ' "$file"
}

self="$(cd "$(dirname "$0")" && pwd -P)/$(basename "$0")"

fail=0
for file in "$@"; do
  # The scanner is allowed to describe the forbidden flags; skip it itself.
  if [ -f "$file" ] && [ "$file" -ef "$self" ]; then
    continue
  fi
  if [ ! -f "$file" ]; then
    echo "error: $file is not a readable file" >&2
    fail=1
    continue
  fi
  offenders=$(scan_file "$file")
  if [ -n "$offenders" ]; then
    printf '%s\n' "$offenders"
    fail=1
  fi
done

# Self-check: the scanner must really flag a bad docker command line.
sample="$(mktemp "${TMPDIR:-/tmp}/no-docker-mounts.sample.XXXXXX")"
trap 'rm -f "$sample"' EXIT
cat > "$sample" <<'EOF'
docker run --rm --volume "$src:/file:ro" alpine /bin/true
EOF
if [ -z "$(scan_file "$sample")" ]; then
  echo "error: scanner did not flag the inline bad sample" >&2
  fail=1
fi
rm -f "$sample"

if [ "$fail" -ne 0 ]; then
  echo "no-docker-mounts: FAILED" >&2
  exit 1
fi
echo "no-docker-mounts: clean"
exit 0
