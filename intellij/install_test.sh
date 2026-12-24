#!/bin/sh
# Installs the plugin as a user does, and checks that its license and notice come along.
#
# Usage: install_test.sh REDVIG MODULE_ZIP LICENSE NOTICE
set -eu

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/module" "$work/ide" "$work/home"
unzip -q "$2" -d "$work/module"
cat > "$work/ide/product-info.json" <<'JSON'
{"name": "IntelliJ IDEA", "version": "2026.1", "buildNumber": "261.1", "productCode": "IU", "dataDirectoryName": "IntelliJIdea2026.1"}
JSON
unset XDG_CONFIG_HOME XDG_DATA_HOME
HOME="$work/home" REDVIG_MODULE_INTELLIJ="$work/module/redvig/lib/redvig.jar" "$1" ide install "$work/ide"

jar=$(find "$work/home" -name redvig.jar)
for file in "$3" "$4"; do
  unzip -p "$jar" "META-INF/$(basename "$file")" | cmp - "$file"
done
echo "OK: $jar"
