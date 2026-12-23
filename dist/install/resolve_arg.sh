#!/bin/sh
# Resolve a runfiles-relative arg (e.g. dist/install/install.ps1) to an
# absolute path that works on every OS. Baked test args are always relative
# to the runfiles root of the target (POSIX) — on Windows the same args do
# not resolve from the exe launcher's cwd, so we fall back to the runfiles
# manifest (which carries absolute paths) and then to the RUNFILES_DIR tree.

resolve_arg() {
  _arg=$1
  if [ -f "$_arg" ]; then
    _abs=$(CDPATH= cd -- "$(dirname -- "$_arg")" 2>/dev/null && pwd)
    if [ -n "$_abs" ]; then
      printf '%s\n' "$_abs/$(basename -- "$_arg")"
      return 0
    fi
    printf '%s\n' "$_arg"
    return 0
  fi
  # The args are package-relative; the runfiles manifest maps them to
  # absolute paths (this is the layout Windows uses).
  if [ -n "${RUNFILES_MANIFEST_FILE:-}" ] && [ -f "$RUNFILES_MANIFEST_FILE" ]; then
    _abs=$(awk -v key="_main/$_arg" 'index($0, key " ") == 1 { print substr($0, length(key) + 2); exit }' "$RUNFILES_MANIFEST_FILE" 2>/dev/null)
    if [ -n "$_abs" ] && [ -f "$_abs" ]; then
      printf '%s\n' "$_abs"
      return 0
    fi
  fi
  # RUNFILES_DIR (the POSIX `bazel test` layout).
  if [ -n "${RUNFILES_DIR:-}" ] && [ -d "$RUNFILES_DIR" ]; then
    for _base in "$RUNFILES_DIR/_main" "$RUNFILES_DIR"; do
      if [ -f "$_base/$_arg" ]; then
        printf '%s\n' "$_base/$_arg"
        return 0
      fi
    done
  fi
  printf '%s\n' "$_arg"
}
