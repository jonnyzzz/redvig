#!/bin/sh
# Lints the scripts in the arguments. It fails when shellcheck is missing: CI must have it.
set -eu
shellcheck --severity=warning "$@"
