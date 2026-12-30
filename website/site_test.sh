#!/bin/sh
# Checks the built site: the pages, the Pages custom domain, the shared assets, the font licenses,
# and the served install scripts — byte-identical to the render outputs (with the embedded script
# IDs recomputing).
# Usage: site_test.sh SITE_DIR INSTALLGEN REDVIG RENDERED_SH RENDERED_PS README SPEED_TOML LICENSE_FILE...
set -eu

fail() { echo "FAIL: $*" >&2; exit 1; }

site=$1
shift
installgen=$1
shift
redvig=$1
shift
rendered_sh=
rendered_ps=
readme=
speed=
remaining=
for arg in "$@"; do
  case "$(basename -- "$arg")" in
    install.sh) rendered_sh="$arg" ;;
    install.ps1) rendered_ps="$arg" ;;
    README.md) readme="$arg" ;;
    speed.toml) speed="$arg" ;;
    *) remaining="$remaining${remaining:+ }$arg" ;;
  esac
done
for v in rendered_sh rendered_ps readme speed; do
  eval "x=\$$v"
  [ -n "$x" ] || fail "missing arg: $v"
done
# The trailing args ($licenses) drive the font-license check.
# shellcheck disable=SC2086
set -- $remaining

# The site must ship the rendered install scripts: the site and the render
# outputs are byte-identical, and the shipped scripts' embedded script IDs
# recompute (specs/distribution/signing.md; specs/distribution/install-scripts.md
# — the shipped scripts are what is signed).
test -s "$site/install.sh" || fail 'missing rendered install.sh'
test -s "$site/install.ps1" || fail 'missing rendered install.ps1'
[ -f "$rendered_sh" ] || fail "rendered install.sh missing: $rendered_sh"
[ -f "$rendered_ps" ] || fail "rendered install.ps1 missing: $rendered_ps"
diff -q "$site/install.sh" "$rendered_sh" >/dev/null || fail 'served install.sh differs from the render output'
diff -q "$site/install.ps1" "$rendered_ps" >/dev/null || fail 'served install.ps1 differs from the render output'
"$installgen" script-id "$site/install.sh" >/dev/null || fail 'served install.sh has a wrong script ID'
"$installgen" script-id "$site/install.ps1" >/dev/null || fail 'served install.ps1 has a wrong script ID'

# A release publishes both signatures, and the core's own keys verify the served bytes.
if [ -e "$site/install.sh.sig" ] || [ -e "$site/install.ps1.sig" ]; then
  "$redvig" verify-script "$site/install.sh" >/dev/null || fail 'install.sh.sig does not verify'
  "$redvig" verify-script "$site/install.ps1" >/dev/null || fail 'install.ps1.sig does not verify'
fi

for page in index.html search/index.html benchmarks/index.html ide/index.html languages/index.html pricing/index.html plugin-testing/index.html privacy/index.html investors/index.html; do
  test -s "$site/$page" || fail "missing page $page"
done
test "$(cat "$site/CNAME")" = redvig.dev || fail 'CNAME is not redvig.dev'
for asset in logo-light.svg mark.svg favicon.ico apple-touch-icon.png preview.png identity.css site.css \
    fonts/InterTight-Variable.woff2 fonts/GeistMono-Variable.woff2; do
  test -s "$site/assets/$asset" || fail "missing asset $asset"
done
grep -q 'https://redvig.dev/' "$site/index.html" || fail 'index.html does not use the production baseURL'

# The homepage shows how to install redvig and how to connect an agent.
for command in 'curl -fsSL https://redvig.dev/install.sh | sh' 'irm https://redvig.dev/install.ps1 | iex' \
    '~/.redvig/bin/redvig mcp'; do
  grep -qF -- "$command" "$site/index.html" || fail "index.html does not show: $command"
done
grep -qF 'redvig ide install' "$site/ide/index.html" || fail 'ide/ does not show how to install the plugin'
test -s "$site/assets/copy.js" || fail 'missing asset copy.js'
grep -q 'assets/copy.js?v=' "$site/index.html" || fail 'index.html does not load the copy buttons'
# Both pages with the measurement render it from data/search_benchmark.toml.
for page in index.html search/index.html; do
  grep -q 'bar-redvig" style=width:[0-9]' "$site/$page" || fail "$page has no search times"
done
for command in rg grep find ls cat head tail sed wc index; do
  grep -qF "<code>$command</code>" "$site/search/index.html" || fail "search/ does not list $command"
done
grep -qF 'https://github.com/jonnyzzz/redvig/tree/main/benchmarks/search' "$site/search/index.html" ||
  fail 'search/ does not link the benchmark'

for command in refs def symbols code outline package; do
  grep -qF "<code>$command</code>" "$site/index.html" || fail "index.html does not list $command"
done
for text in 'Text and regex' 'Uses and callers' Implementations Declarations 'Code patterns' 'File outlines' Packages; do
  grep -qF "<li>$text</li>" "$site/index.html" || fail "index.html does not list: $text"
done
# The languages: what redvig knows, and what is only planned.
<<<<<<< HEAD
for language in Java Kotlin C C++ 'C#' Go Python JavaScript TypeScript Rust; do
=======
for language in Java Kotlin C C++ Go Python JavaScript TypeScript Rust C#; do
>>>>>>> origin/large-repositories
  grep -qF "<li>$language</li>" "$site/languages/index.html" || fail "languages/ does not list $language"
done
grep -qF '<li>COBOL</li>' "$site/languages/index.html" && fail 'languages/ says that the syntax of COBOL works'
grep -q 'Planned next:.*COBOL' "$site/languages/index.html" || fail 'languages/ does not say that COBOL is planned'
# Pricing: three cards, the shared index that does not exist yet, and the contact address.
for id in plan-personal plan-team plan-enterprise shared-index; do
  grep -qE "id=\"?$id\"?[ >]" "$site/pricing/index.html" || fail "pricing/ has no $id"
done
grep -q 'In development' "$site/pricing/index.html" || fail 'pricing/ does not say that the shared index is in development'
grep -q 'In development' "$site/investors/index.html" && grep -q 'Planned' "$site/investors/index.html" || fail 'investors/ does not say what does not exist yet'
grep -qF 'mailto:poc@redvig.dev' "$site/investors/index.html" || fail 'investors/ has no contact address'
grep -qF 'mailto:poc@redvig.dev' "$site/pricing/index.html" || fail 'pricing/ has no contact address'

# The agent runs: rendered on both pages, with the losses and the way to the data.
for page in index.html benchmarks/index.html; do
  grep -q 'Six questions about large repositories' "$site/$page" || fail "$page does not show the agent runs"
  grep -qi 'no clear difference' "$site/$page" || fail "$page does not say where there was no gain"
done
grep -q 'benchmarks/agent/results' "$site/benchmarks/index.html" || fail 'the benchmarks page does not link its data'
grep -q 'NaN\|<no value>\|%!' "$site/benchmarks/index.html" "$site/index.html" && fail 'a number is missing on a page'

# Every audience has its way from the first screen, and every page names the person behind redvig.
for id in install pilot back about; do
  grep -qE "id=\"?$id\"?[ >]" "$site/index.html" || fail "index.html has no section $id"
done
for link in '#install' '#pilot' /investors/ /agents.md; do
  sed -nE '/class="?hero wrap/,/id="?example/p' "$site/index.html" | grep -qE "href=\"?$link[\" >]" || fail "the first screen does not link $link"
done
find "$site" -name '*.html' | while read -r file; do
  sed -n '/<footer/,$p' "$file" | grep -qE 'href="?https://jonnyzzz.com/?[" >]' || fail "$file does not link jonnyzzz.com in its footer"
done

# Support for the author: on both pages, and in the footer of every page.
for page in index.html search/index.html pricing/index.html plugin-testing/index.html; do
  for link in 'https://buy.stripe.com/00wbJ29Z91v6fWd7ZnaZi0d' 'https://github.com/sponsors/jonnyzzz'; do
    grep -qF "$link" "$site/$page" || fail "$page does not link $link"
  done
done
for page in index.html pricing/index.html; do
  grep -q 'button-coffee' "$site/$page" || fail "$page has no coffee button"
done

# The privacy policy: the event with its fields, and the ways to turn it off. //cli:telemetry_end_to_end
# compares its example with the real event.
for text in redvig_active api_key distinct_id version platform days mcp_rg mcp_rg_failed cli_rg cli_rg_failed '$process_person_profile' '$geoip_disable' \
    'redvig telemetry' 'redvig telemetry on' 'redvig telemetry off' '~/.redvig/telemetry-allowed' \
    'https://hog.jonnyzzz.com/i/v0/e/' 'https://us.i.posthog.com/i/v0/e/' \
    REDVIG_ANALYTICS=0 DO_NOT_TRACK=1 '~/.redvig/no-telemetry' '~/.redvig/telemetry/state.json' \
    '~/.redvig/no-update' REDVIG_NO_UPDATE=1 '~/.redvig/index' .env REDVIG_NO_INDEX=1; do
  grep -qF -- "<code>$text</code>" "$site/privacy/index.html" || fail "privacy/ does not name $text"
done
grep -qF 'mailto:poc@redvig.dev' "$site/privacy/index.html" || fail 'privacy/ has no contact address'
for text in 'December 29, 2026' '0.14.1-g0123456789ab' 'off until you say yes' 'Send them? [y/N]' 'Before 0.14' 'on by default' \
    'Art. 6(1)(a)' 'Art. 6(1)(b)' 'Art. 6(1)(f)' 'standard contractual clauses' Cloudflare PostHog GitHub Stripe; do
  grep -qF -- "$text" "$site/privacy/index.html" || fail "privacy/ is missing $text"
done
find "$site" -name '*.html' | while read -r file; do
  sed -n '/<footer/,$p' "$file" | grep -qE 'href="?/privacy/' || fail "$file has no link to privacy/ in its footer"
  sed -n '/<footer/,$p' "$file" | grep -qE 'href="?https://jonnyzzz[.]com/impressum/"?>Impressum</a>' || fail "$file has no Impressum in its footer"
done
grep -qE 'href="?/privacy/#usage' "$site/index.html" || fail 'index.html does not link the usage event'
grep -qF 'off until you say yes' "$site/index.html" || fail 'index.html does not say statistics need consent'
grep -qF 'redvig telemetry off' "$site/index.html" || fail 'index.html does not say how to withdraw consent'
grep -qF 'only after a yes' "$site/agents.md" || fail 'agents.md does not require the user to say yes'
grep -qF 'off until you say yes' "$site/llms.txt" || fail 'llms.txt does not say statistics need consent'

# The pages for agents: linked, short, and each command in them exists.
grep -qE 'href="?/agents.md' "$site/index.html" || fail 'index.html does not link agents.md'
grep -qF 'https://redvig.dev/agents.md' "$site/llms.txt" || fail 'llms.txt does not link agents.md'
test "$(wc -c < "$site/agents.md")" -lt 5000 || fail 'agents.md is too long for its readers'
for command in $(grep -oE '`redvig [a-z]+' "$site/agents.md" | cut -d' ' -f2 | sort -u); do
  "$redvig" "$command" --help >/dev/null 2>&1 || fail "agents.md names the command $command, which redvig does not have"
done
for language in $(grep -oE '<li>[A-Z][A-Za-z+#]*</li>' "$site/languages/index.html" | sed 's/<[^>]*>//g' | head -10); do
  grep -qF "$language" "$site/agents.md" || fail "agents.md does not name $language"
done
for url in $(grep -ohE 'https://redvig\.dev/[a-z/.0-9]*' "$site/agents.md" "$site/llms.txt" | sed 's/[.)]*$//' | sort -u); do
  path="$site/${url#https://redvig.dev/}"
  test -s "$path" || test -s "$path/index.html" || fail "a page for agents links $url, which does not exist"
done

# README.md says the same as the site: the message, the install commands, the languages, and the measurements.
for text in 'Faster coding agents in large repositories.' 'https://redvig.dev/)' \
    'curl -fsSL https://redvig.dev/install.sh | sh' 'irm https://redvig.dev/install.ps1 | iex' \
    'website/static/assets/preview.png' "redvig $(sed -n 's/^version = "\(.*\)"/\1/p' "$speed") and ripgrep $(sed -n 's/^ripgrep = "\(.*\)"/\1/p' "$speed")"; do
  grep -qF -- "$text" "$readme" || fail "README.md does not have: $text"
done
for language in $(grep -oE '<li>[A-Z][A-Za-z+#]*</li>' "$site/languages/index.html" | sed 's/<[^>]*>//g' | head -10); do
  grep -qF "$language" "$readme" || fail "README.md does not name $language"
done
for command in refs def symbols code outline package rg; do
  grep -qF "\`redvig $command " "$readme" || fail "README.md does not show redvig $command"
done
awk -F' = ' '
  function thousands(n) { return n < 1000 ? n : int(n / 1000) "," sprintf("%03d", n % 1000) }
  $1 == "repository" { gsub(/"/, "", $2); name = $2 }
  $1 == "files" { files = thousands($2) }
  $1 == "rg_ms" { rg = thousands($2) }
  $1 == "redvig_ms" { print "| " name " | " files " | " rg " ms | " thousands($2) " ms |" }
' "$speed" | while read -r row; do
  grep -qF -- "$row" "$readme" || fail "README.md does not have the measurement: $row"
done
for percent in $(grep -oE '<dt>[^<]*% time</dt>' "$site/index.html" | sed 's/<[^>]*>//g; s/ time//'); do
  grep -qF -- "**$percent time" "$readme" || fail "README.md does not have the result of the homepage: $percent time"
done
for url in $(grep -ohE 'https://redvig\.dev/[a-z/.0-9]*' "$readme" | sed 's/[.)]*$//' | sort -u); do
  path="$site/${url#https://redvig.dev/}"
  test -s "$path" || test -s "$path/index.html" || fail "README.md links $url, which does not exist"
done

# The link preview: a large picture with its text, on every page.
for page in $(cd "$site" && find . -name index.html); do
  for name in 'property="\{0,1\}og:title' 'property="\{0,1\}og:description' 'name="\{0,1\}twitter:card"\{0,1\} content="\{0,1\}summary_large_image' \
      'property="\{0,1\}og:image"\{0,1\} content="\{0,1\}https://redvig.dev/assets/preview.png'; do
    grep -q "$name" "$site/$page" || fail "$page has no link preview: $name"
  done
done

# A page asks no other site for anything until the reader follows a link.
if grep -rhoE '<(img|script|iframe|video|audio|source)[^>]* src="?(https?:)?//[^" >]*' "$site" --include='*.html' | grep -v '//redvig.dev/'; then
  fail 'a page loads something from another site'
fi
grep -qF '60,000 bytes' "$site/search/index.html" || fail 'search/ does not tell the limit of an MCP answer'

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
