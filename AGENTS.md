# Agent notes for redvig

## Product

- **redvig is a new product** for the market. It gives AI coding agents fast search in large repositories, from an index: text, declarations, and uses, on the command line and over MCP. That is the value to lead with. It can also connect an agent to the user's own JetBrains IDE; mention that second and briefly. This repository holds it and its website, [redvig.dev](https://redvig.dev/).
- **devrig ([devrig.dev](https://devrig.dev/)) is the previous version, not redvig.** Never sell, install, or document devrig on redvig pages, and never present devrig's claims or numbers as redvig's. You may mention it only as "our previous version", for example when linking to its published eval findings.
- redvig works with any coding agent and any model provider or subscription. It is built on an open-source core.

## Build

- **Bazel is the root build system** for the whole repository: the website now, then the install scripts and their tests, and the Rust core. See [specs/build/bazel.md](specs/build/bazel.md).
- Always run Bazel through the committed wrapper, `./bazelw` (`bazelw.cmd` on Windows). Never ask anyone to install Bazel. The wrapper pins Bazelisk by SHA-256, and `.bazelversion` pins Bazel.
- `./bazelw test //...` builds and tests the hermetic default — Layer 1 unit tests plus the `sh -n`
  lint, with nothing requiring a host tool or network. CI runs `--config=ci --config=ci-<os>` on each
  runner, re-enabling the tagged lanes that runner supports (Docker, shellcheck, pwsh, the native macOS install).
- Bazel 9 has no built-in shell rules. Load `sh_binary` and `sh_test` from `@rules_shell`.
- Commit `MODULE.bazel.lock`. CI fails when it is stale.
- The CLI workspace lives at `cli/` (Rust, `cli/Cargo.toml`, core crate at `cli/redvig/`). `cargo test` from `cli/` works for developers; Bazel is still the build.
- `cli/VERSION` holds only the base major version (`0`). The effective version is `<major>-dev` for local builds and `<major>.<suffix>` when CI passes `--//cli:version_suffix=<run_number>.<run_attempt>-g<sha12>` once per candidate and shares the result across all runners (`--//cli:release` marks a release build; release eligibility is an explicit build input, independent of the label).
- `//cli:docker_static_check` is Docker-gated and excluded from default runs: run it with `--test_tag_filters=requires-docker`. `.bazelrc` passes the caller's `DOCKER_HOST` through. On Linux/CI the default `/var/run/docker.sock` works; with Docker Desktop on macOS either enable "Allow the default Docker socket" or `export DOCKER_HOST=unix://$HOME/.docker/run/docker.sock` before running the check. Docker Desktop file sharing is not needed.

## CLI

- The `redvig` core binary is **Rust**, plus a Rust install-script generator. The command surface is
  [specs/cli/README.md](specs/cli/README.md); the language, build, targets, and dependency policy are in
  [specs/cli/rust.md](specs/cli/rust.md). Build it with Bazel (`./bazelw`), never with system cargo;
  `cargo test` is a developer convenience.
- `cli/VERSION` contains only the base major version. CI appends a suffix once per candidate
  and shares the result across all runners. The release commit records it in
  `dist/install/release/version.txt` so later site builds can use the same value.

## JVM

- JVM jars come from Maven into the `@jvm` repository, locked in `maven_install.json`. After changing
  `maven.install` in `MODULE.bazel`, run `REPIN=1 ./bazelw run @jvm//:pin` and commit the lock file.

## Work on redvig with redvig

- Use the released redvig for questions about this code, before `grep`: `~/.redvig/bin/redvig refs NAME`, `def Type.member`,
  `symbols PATTERN`, `outline FILE`. Install it as [redvig.dev/agents.md](https://redvig.dev/agents.md) says.
- When an answer cost you a second call, or was wrong, or had too much in it, write that into a GitHub issue with the call and the
  answer. These are our best reports.
- Set `REDVIG_ANALYTICS=0` in tests and scripts.

## IntelliJ plugin

- The plugin lives in `intellij/`; [specs/intellij/plugin.md](specs/intellij/plugin.md) is its contract
  with the CLI. `./bazelw build //intellij:plugin` builds `bazel-bin/intellij/redvig-intellij.zip`.
- Keep it minimal. It has a port file (`~/.redvig/ide/<pid>.json`), a Unix domain socket that runs JARs which
  redvig signed, and the `RedvigEntry` API. Prompts, agent tools, and `kotlinc` belong in the CLI. Do not
  add an HTTP or MCP server, or a new kind of request, to the plugin.
- Code that redvig runs in the IDE goes into `intellij/src/runtime` (`redvig-runtime.jar`, sent with every request),
  so it changes without a new plugin.
- Private keys never go into the repository. The only exception is `intellij/keys/dev.hex`, which release plugins
  do not trust.
- What agents learn about the IDE is in `cli/redvig/guides/*.md` ([specs/intellij/guides.md](specs/intellij/guides.md)). After a change of an
  example, run `//intellij:guides_smoke` in a real IDE.
- redvig connects the user's own IDE to an agent; it does not compete with the IDE. It may download an IDE from
  JetBrains' official CDN and start it, and nothing more: it does not change IDE settings, accept agreements, or
  answer first-run and trust dialogs. Give the agent and the user instructions instead.
- It bundles no libraries; JSON is a small writer. IntelliJ jars are compile-only. `//intellij:tests` checks
  that the ZIP holds only our classes.
- It supports IntelliJ 2026.1 (build 261) and later. Keep `since-build` in `plugin.xml` and
  `INTELLIJ_BUILD` in `MODULE.bazel` in step.

## Website

- The site is Hugo under `website/`. Hugo runs **only** through Bazel, as a pinned release binary (`tools/hugo/extensions.bzl`) picked by toolchain resolution:
  - `./bazelw build //website:site` makes the production build in `bazel-bin/website/site/`, and `//website:site_test` checks it.
  - `./bazelw run //website:dev [-- PORT]` runs the live-reload preview at `http://localhost:1313/`.
- Never build or serve the site any other way: no local `hugo`, `python -m http.server`, `npx serve`, or opening HTML from disk. `layouts/baseof.html` fails the build unless `HUGO_REDVIG_BAZEL=1` is set by our Bazel targets. Keep that guard.
- `tools/hugo/extensions.bzl` pins the Hugo version and the SHA-256 of each platform's archive. The build action blocks the network and runs with `--panicOnWarning`, so fix deprecation warnings rather than silencing them.
- Docker is not part of the website build. Keep it for tests that need a container, such as the install-script lanes.
- Pages:
  - `layouts/baseof.html` holds the shared head, nav, and footer.
  - `layouts/home.html` is the homepage.
  - `layouts/search.html` with `content/search.md` is `/search/`. The search times on it and on the homepage
    come from `data/search_benchmark.toml`; never write a number into a layout.
  - `layouts/languages.html` with `content/languages.md` is `/languages/`; `data/languages.toml` has the lists. Keep what works
    today apart from what is planned.
  - `layouts/benchmarks.html` with `content/benchmarks.md` is `/benchmarks/`. Its numbers come from `data/agent_benchmark.json`,
    which `benchmarks/agent/export.py` makes from the published runs.
  - `layouts/ide.html` with `content/ide.md` is `/ide/`: connecting a JetBrains IDE.
  - `layouts/pricing.html` with `content/pricing.md` is `/pricing/`.
  - `layouts/privacy.html` with `content/privacy.md` is `/privacy/`. It says only what is true of the code: a change of what
    redvig stores or requests, or of what a page loads from another site, changes it and its date too.
  - Build asset and page links with `relURL` so they work from any page.
- **`README.md` goes together with the site.** It has the same message, install commands, commands, languages, measurements,
  and offers, and links redvig.dev. Change both in one pull request. `//website:site_test` compares the main parts.
- `website/static/assets/preview.png` is the link preview for social media. When `website/data/speed.toml` or the
  headline changes, make it again with `node brand/build-assets.cjs`, and look at it.
- Deploy: `.github/workflows/pages.yml` publishes to GitHub Pages on push to `main`. The custom domain is `redvig.dev`, behind Cloudflare DNS.

## CLI and releases

- The search and viewing commands (`rg`, `grep`, `find`, ...) are the same functions in the CLI and in MCP:
  add one in `cli/redvig/src/tools/`, and both have it. [specs/cli/search.md](specs/cli/search.md) is the
  contract: a command only reads, an unsupported option is an error, and the index never changes an answer.
- The core is Rust, in `cli/redvig`; [specs/cli/README.md](specs/cli/README.md) is its command surface.
- From 0.14, usage statistics are off until a person says yes. Nothing about usage is stored or sent before that.
- With consent, redvig sends one event, `redvig_active`, at most once a week per installation. It counts calls and failures.
  Never add a heartbeat, or an event for a command, session, or tool call. A new event or field needs a change of
  [specs/cli/telemetry.md](specs/cli/telemetry.md) and of the privacy policy first. Never send a real event from a test or
  by hand, and set `REDVIG_ANALYTICS=0` where a script runs a release.
- A new crate needs its `licenses/<id>.cdx.json` in the same change: `python3 tools/licenses/crate_cdx.py CARGO`
  drafts the missing ones.
- Releases follow [specs/distribution/release-process.md](specs/distribution/release-process.md). Changing
  the install templates or the module table changes the signed scripts, so it lands only with a release.
- The release keys never enter the repository, CI, or a log.

## Commercial messaging

- **Three offers:**
  - **Personal** is free for personal use. The main CTA is to try it and tell us what you find, with feedback through GitHub issues.
  - **Shared index** is a subscription, "call us": a server indexes a company's repositories once for all agents and people.
    It does not exist yet. Say so, and make no claim about its speed. The 1,000 agents on the pricing page are arithmetic from
    our measured index time.
  - **Enterprise** is "call us". It is fine-tuned to the customer's agents, IDEs, model providers, and tools.
- **What we sell:** a paid proof-of-concept and an enterprise support contract. That revenue pays for infrastructure, evals, and product work to make redvig the best way to give AI agents real tools.
- **Contact:** `poc@redvig.dev`. Every page links https://jonnyzzz.com and names Eugene Petrenko as the person who builds redvig. Do not copy personal rates, terms, or wording from that page.
- **Focus:** large repositories.
- We are raising to continue the development of the product, and for evals. Say so plainly on the pricing page.
