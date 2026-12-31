#!/bin/bash
# Experiments in a macOS virtual machine on this Mac, away from its files and settings. See README.md.
#   lab.sh setup                                 make the machine that all experiments start from
#   lab.sh run [-o DIR] [FILE...] -- COMMAND     run COMMAND in a fresh copy of it, then delete the copy
#   lab.sh shell                                 the same, with a shell in it
#   lab.sh status                                the machines and their disks
set -euo pipefail

IMAGE=${LAB_IMAGE:-ghcr.io/cirruslabs/macos-golden-gate-base:latest}
BASE=redvig-lab
CPUS=${LAB_CPUS:-8}
MEMORY=${LAB_MEMORY:-16384}  # MB
DISK=${LAB_DISK:-}           # GB; empty: as in the image
VMS=${TART_HOME:-$HOME/.tart}/vms
HERE=$(cd "$(dirname "$0")" && pwd)

die() { echo "lab: $*" >&2; exit 1; }
# Not with `tart list`: it asks diskutil about every image, and that can hang on a Mac with a stuck disk image service.
exists() { [ -d "$VMS/$1" ]; }
guest() { tart exec "$1" /bin/zsh -lc "$2"; }

# boot NAME [OPTION]: starts it without a window, and waits until it takes commands. No clipboard or sound is shared.
boot() {
  tart run "$1" --no-graphics --no-audio --no-clipboard "${@:2}" >"$logs/$1.log" 2>&1 &
  for _ in $(seq 90); do
    if tart exec "$1" /usr/bin/true >/dev/null 2>&1; then return; fi
    kill -0 $! 2>/dev/null || die "$1 did not start: $(tail -3 "$logs/$1.log")"
    sleep 2
  done
  die "$1 takes no commands after 3 minutes"
}

setup() {
  exists "$BASE" && die "$BASE is there. To make it again: tart delete $BASE"
  new=$BASE-new
  exists "$new" && tart delete "$new"
  tart clone "$IMAGE" "$new"
  tart set "$new" --cpu "$CPUS" --memory "$MEMORY" ${DISK:+--disk-size "$DISK"}
  boot "$new"
  tart exec -i "$new" /bin/zsh -l -s < "$HERE/provision.sh"
  tart stop "$new"
  wait
  tart rename "$new" "$BASE"
}

# experiment OUT INTERACTIVE COMMAND FILE...
experiment() {
  local out=$1 interactive=$2 command=$3
  shift 3
  exists "$BASE" || die "no $BASE yet: lab.sh setup"
  name=redvig-run-$$
  trap 'tart stop "$name" >/dev/null 2>&1 || true; wait; tart delete "$name" >/dev/null 2>&1 || true; rm -rf "$logs"' EXIT
  tart clone "$BASE" "$name"
  tart set "$name" --random-mac
  # Copies of the files, in a directory that the machine can only read: `tart exec -i` breaks off after some megabytes.
  mkdir "$logs/in"
  for file in "$@"; do cp -Rc "$file" "$logs/in/"; done
  boot "$name" --dir="in:$logs/in:ro"
  guest "$name" 'mkdir -p ~/out && cp -R "/Volumes/My Shared Files/in" ~/in'
  local status=0
  if [ "$interactive" = yes ]; then
    tart exec -it "$name" /bin/zsh -l || status=$?
  else
    guest "$name" "cd ~/in && $command" || status=$?
  fi
  if [ -n "$out" ]; then
    mkdir -p "$out"
    # The tar of macOS, not one from PATH: it refuses `..`, and does not write through links, so nothing lands outside of DIR.
    tart exec "$name" /usr/bin/tar -C /Users/admin/out -cf - . | /usr/bin/tar -C "$out" -xf -
  fi
  return "$status"
}

command -v tart >/dev/null || die 'tart is missing: brew install openai/tools/tart'
logs=$(mktemp -d "${TMPDIR:-/tmp}/redvig-lab.XXXXXX")
case ${1:-} in
  setup) setup; rm -rf "$logs" ;;
  shell) shift; experiment '' yes '' "$@" ;;
  status) du -sh "$VMS"/* ;;
  run)
    shift
    out='' files=()
    while [ $# -gt 0 ] && [ "$1" != -- ]; do
      if [ "$1" = -o ]; then out=$2; shift 2; else [ -e "$1" ] || die "$1: no such file"; files+=("$1"); shift; fi
    done
    [ $# -gt 1 ] || die 'the command is missing: lab.sh run FILE... -- COMMAND'
    shift
    experiment "$out" no "$*" ${files[@]+"${files[@]}"} ;;
  *) sed -n '2,6s/^# \{0,1\}//p' "$0"; exit 2 ;;
esac
