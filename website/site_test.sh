#!/bin/sh
# Checks the built site: the pages, the Pages custom domain, the shared assets, and the font licenses.
# Usage: site_test.sh SITE_DIR LICENSE_FILE...
set -eu

site=$1
shift
fail() { echo "FAIL: $*" >&2; exit 1; }

# The site must ship the rendered install scripts (the install_scripts rule
# renders them; the website build takes them as inputs).
test -s "$site/install.sh" || fail 'missing rendered install.sh'
test -s "$site/install.ps1" || fail 'missing rendered install.ps1'
grep -q 'redvig-release: version=' "$site/install.sh" || fail 'install.sh has no release header line'
grep -q 'redvig-release: version=' "$site/install.ps1" || fail 'install.ps1 has no release header line'

for page in index.html pricing/index.html plugin-testing/index.html; do
  test -s "$site/$page" || fail "missing page $page"
done
test "$(cat "$site/CNAME")" = redvig.dev || fail 'CNAME is not redvig.dev'
for asset in logo-light.svg mark.svg favicon.ico apple-touch-icon.png preview.png identity.css site.css \
    fonts/InterTight-Variable.woff2 fonts/GeistMono-Variable.woff2; do
  test -s "$site/assets/$asset" || fail "missing asset $asset"
done
grep -q 'https://redvig.dev/' "$site/index.html" || fail 'index.html does not use the production baseURL'

# Every served font needs its OFL text beside it and a /licenses file that records its exact SHA-256.
if command -v sha256sum >/dev/null 2>&1; then sha() { sha256sum "$1" | cut -d' ' -f1; }
else sha() { shasum -a 256 "$1" | cut -d' ' -f1; }; fi
for font in "$site"/assets/fonts/*.woff2; do
  name=$(basename "$font" .woff2)
  test -s "$site/assets/fonts/${name%-Variable}-OFL.txt" || fail "no license text beside $name.woff2"
  hash=$(sha "$font")
  grep -l "\"$hash\"" "$@" >/dev/null 2>&1 || fail "no /licenses file records $name.woff2 (sha256 $hash)"
done
echo "OK: $site"
