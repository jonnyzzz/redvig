#!/bin/sh
# Update end to end with the updater fixture build; see update_e2e.py.
# Usage: update_e2e.sh INSTALLGEN FIXTURE_CORE SIGNER VERSION_FILE TEMPLATE_SH TEMPLATE_PS TEST_PY SHIPPED_CORE
set -eu

. "$(dirname "$0")/fixture-env.sh"

# The shipped core must not have the test seams.
if grep -q REDVIG_TEST_UPDATE "$8"; then
  echo "FAIL: the shipped core reads REDVIG_TEST_UPDATE_* variables" >&2
  exit 1
fi

trap teardown EXIT
setup_work "$1" "$2" "$(tr -d '[:space:]' < "$4")" "$5" "$6"
python3 "$7" "$WORK_DIR" "$2" "$3" "$1" "$5" "$6" "$PLATFORM"
