# Bazel build

Bazel is the root build system for the whole repository. One command builds and tests everything:

```sh
./bazelw test //...
```

## No install needed: `./bazelw`

Bazel has no official wrapper like `gradlew`. Its launcher is [Bazelisk](https://github.com/bazelbuild/bazelisk),
which reads `.bazelversion` and downloads that Bazel. We commit a tiny wrapper around it:

| File | Job |
|---|---|
| `bazelw` (POSIX `sh`) and `bazelw.cmd` (Windows) | Download Bazelisk `v1.31.0` for this OS and CPU, check its SHA-256, cache it in `~/.cache/redvig/bazelisk/` (`%LOCALAPPDATA%\redvig\bazelisk\` on Windows), and run it with the given arguments |
| `.bazelversion` | Pins Bazel (`9.3.3`). Bazelisk downloads it into `~/.cache/bazelisk/` and checks Bazel's signature |

What the machine needs: `sh`, `curl` or `wget`, and `sha256sum` or `shasum` — the same tools the
install scripts need ([install-scripts.md](../distribution/install-scripts.md)). Bazel fetches the
pinned Hugo binary, the Rust toolchain, and, on Linux, the musl C toolchain that links the static
binary. Two platforms also need the vendor's linker and SDK, which Bazel cannot download:

| Host | Also needs |
|---|---|
| Linux | nothing |
| macOS | Xcode Command Line Tools (`xcode-select --install`): the system linker and SDK |
| Windows | Visual Studio Build Tools with the C++ workload (the MSVC linker and Windows SDK), and Git for Windows, whose Bash runs `sh_test` (Bazel finds it, or set `BAZEL_SH`) |

GitHub's hosted runners have all of these.

To upgrade: change `.bazelversion`. To upgrade Bazelisk: change the version and the four (plus two
Windows) hashes in the wrappers, using the `digest` values from the GitHub release.

## Layout

```
MODULE.bazel                    Bazel modules (bzlmod; Bazel 9 has no WORKSPACE)
MODULE.bazel.lock               resolved module graph, committed; CI fails when stale (--config=ci)
.bazelrc                        shared flags; machine flags go in user.bazelrc (git-ignored)
BUILD.bazel                     the root package
tools/hugo/                     Hugo toolchain: pinned binaries (extensions.bzl), rules (defs.bzl), action script
tools/install_scripts/defs.bzl  the Starlark `install_scripts` rule definition
website/BUILD.bazel             //website:site, //website:site_test, //website:dev
cli/                            Rust workspace: redvig (the core), installgen (the generator), testing
                                (the fake cores), VERSION (the base major version)
dist/install/                   install.sh / install.ps1 templates, the module table, the `install_scripts` rule usage, the rendered outputs, their tests (//dist/install:*_test), and the committed `.sig` files (//dist/install/release:*)
licenses/                       one CycloneDX file per third-party component + the licenses:*_test checks
maven_install.json              Maven jars for @jvm, locked with hashes; CI fails when stale
tools/kotlin/                   Kotlin toolchain: API 2.3 and JVM 21, the oldest IDE the plugin supports
intellij/                       //intellij:plugin, //intellij:module, //intellij:tests
```

| Target | What it does |
|---|---|
| `//website:site` | The production site as a directory, `bazel-bin/website/site/` |
| `//website:site_test` | Checks pages, `CNAME`, assets, that the served install scripts are byte-identical to the `render` outputs, and each committed `.sig` (`//dist/install/release`) against the rendered script it ships with |
| `//website:dev` | `bazel run` it for the live-reload preview (`-- PORT` to change the port) |
| `//cli/redvig` | The core binary, one per target (toolchain-pinned, static musl for Linux) |
| `//cli/redvig:test` | The Rust unit tests, one per target |
| `//cli/installgen` | The install-script generator binary — `render` (pure) and `validate` (release-time) modes |
| `//cli/installgen:test` | The generator's own unit tests |
| `//cli/testing:fake_core` | The test-only fake core, Windows script-test fixture (named `redvig.exe`) |
| `//cli/testing:fake_core_sh` | The test-only POSIX fake core, a tiny executable `sh` script (named `redvig`) |
| `//dist/install:install.sh` / `//dist/install:install.ps1` | The rendered install scripts, from `dist/install/` by `//cli/installgen` via the `install_scripts` rule |
| `//licenses:*_test` (shorthand for the tests in `//licenses`) | The CycloneDX 1.6 schema and required-fields checks on `licenses/*.cdx.json` |
| `//dist/install:*_test` (shorthand for the tests in `//dist/install`) | The script-lane and lint tests on the rendered scripts (`sh -n`, shellcheck, PSScriptAnalyzer, Docker lanes) |
| `//intellij:plugin` | The IntelliJ plugin ZIP, `bazel-bin/intellij/redvig-intellij.zip` ([plugin.md](../intellij/plugin.md)) |
| `//intellij:tests` | Plugin tests: signatures, socket, port file, execution, and ZIP layout |
| `//intellij:runtime_tests` | Tests of the script helpers that need no IDE ([script-api.md](../intellij/script-api.md)) |
| `//intellij:shellcheck` | shellcheck on the scripts in `intellij/smoke/`, tagged `requires-shellcheck` |

(The `//licenses:*_test` target lives in the target state here; the `licenses/BUILD.bazel` it needs —
with an actual `*_test` rule, not just the committed filegroup — lands with the first implementation PR,
as do every other Rust target.)

## How the website builds

Hugo is a single static Go binary, and the site uses no Sass, image processing, or JS pipes. So the
build uses a plain Hugo release binary as a Bazel toolchain rather than a container:

1. `tools/hugo/extensions.bzl` declares one repository per platform: Linux and Windows (amd64 and
   arm64), and macOS (universal). Each archive is pinned by the SHA-256 from Hugo's `checksums.txt`.
   macOS ships only a `.pkg`, so a small repository rule unpacks it with `pkgutil`.
2. `tools/hugo/BUILD.bazel` registers a toolchain for each one. Toolchain resolution picks the one for
   the machine that runs the build, and only that archive is downloaded. The per-platform targets are
   tagged `manual` so that `//...` does not fetch them all.
3. `hugo_site` declares every file under `content/`, `layouts/`, `static/`, and `hugo.toml` as inputs.
   The action copies them out of the sandbox (Hugo does not follow the sandbox's symlinks) and runs
   Hugo with an empty environment, a private `HOME` and cache, and `block-network`.
4. The action key covers the sources, the action script, and the Hugo binary. So results are shared
   across machines through a disk or remote cache, and the action can run on remote executors.
5. `bazel run //website:dev` runs the same binary as a live-reload server on the real `website/`
   directory, so edits reload. It is a `bazel run` target, not a build action.

The output is byte-for-byte identical to the earlier Docker-based build (checked with `diff -r` on
2026-11-26).

We considered and dropped two alternatives:

- **Hugo in the pinned Docker image.** This was the first version. It needed a running Docker daemon
  that Bazel cannot see. It pulled the image during the build, outside Bazel's fetch and cache, and
  ignored `DOCKER_HOST`. Its cache keys depended on the host's docker path, it could not run remotely
  or on Windows runners, and Docker Desktop needs a paid licence in larger companies.
- **Building Hugo from source with `rules_go`.** This would be the most hermetic, but it adds a large
  Go dependency graph and a slow first build for no gain over checksum-pinned releases.

Windows note: the `hugo_site` action is a POSIX `sh` script, so the website is built and deployed on
Linux only (`pages.yml`). The website targets (`//website:site`, `//website:site_test`,
`//website:dev`) and the `//tools/hugo:hugo` symlink are marked incompatible with Windows, so
`//...` on Windows skips them cleanly; they still build on Linux and macOS. The Windows Hugo
toolchains stay registered, so resolution on Linux and macOS is unchanged.

## The Rust core

The [test strategy](../distribution/test-strategy.md) maps onto Bazel like this:

| Piece | Bazel shape |
|---|---|
| `render(templates, render_version, modules)` generator | A Rust binary target (`//cli/installgen`, `render` mode) and a Starlark rule `install_scripts(templates, module_table)` (`tools/install_scripts/defs.bzl`) that calls it and checks the output. The build runs `render` only — it never downloads, never checks `path` against archive bytes, and never touches the network |
| `//dist/install:release_match_test` | Layer 1, every OS: the rendered scripts' IDs equal `dist/install/release/script-ids.txt`, and both signatures are there and verify, once a release is recorded ([release-process.md](../distribution/release-process.md) § PR check) |
| `validate` the archives | The release-time mode of `//cli/installgen` — given the archives (local files or downloaded URLs), checks size, SHA-256, `path` existence, and the license id — a manual Bazel target tagged `manual` + `requires-network`, run only by the release workflow |
| Rendered `install.sh` / `install.ps1` | Outputs of that rule (`//dist/install:install.sh`, `//dist/install:install.ps1`). `//website:site` takes them as inputs, so the site always ships the scripts it was tested with — the rendered scripts are the only source; nothing is committed to `website/static/` for them. The site test checks each committed `.sig` (`//dist/install/release`) against the rendered script it ships with — once signing lands; until then no `.sig` is published and auto-update is off |
| Layer 1: Rust unit tests, script text, licenses | `rules_rust` tests (`//cli/...`, `//licenses:*_test`), on every OS. They are hermetic and cacheable |
| Layer 1b: script lint (`sh -n`) | A plain `sh_test` (`//dist/install:*_test`), on every OS. It is hermetic and cacheable |
| Layer 1b: script lint (shellcheck, PSScriptAnalyzer) | `sh_test` wrapping the host tool, tagged `requires-shellcheck` / `requires-pwsh` and carrying `target_compatible_with` (`linux` / `windows` — shellcheck runs on Linux only, because the scripts are identical everywhere). The `sh_test` carries `local = True` and `env_inherit = ["PATH"]`, so the host tool is found under `--incompatible_strict_action_env`; the first implementation PR verifies one real target early. They run in CI where the tools are present; `sh -n` and the CycloneDX checks run everywhere |
| Layer 2: container lanes (ubuntu, debian, fedora, alpine) | `sh_test` with `tags = ["requires-docker", "no-remote-exec"]`, `target_compatible_with = ["@platforms//os:linux"]`, and images pinned by digest. This is where Docker belongs: the container is the thing under test. Find `docker` through a repository rule that also passes `DOCKER_HOST` and `DOCKER_CONTEXT`. Lanes never bind-mount host paths (no `-v`, `--volume`, or `--mount`) and never read the user's `HOME`: files go into a container with `docker create`, `docker cp`, and `docker start`, and images are built with `docker build`. Bazel's output base can sit under the home folder (on macOS it is `~/Library/Caches/bazel`), and Docker must never need that folder shared. `//tools:no_docker_mounts_test` enforces the rule |
| Layer 3: native macOS | Tests with `target_compatible_with = ["@platforms//os:osx"]`, tagged `requires-macos`: `//dist/install:macos_native`. They need only what every Mac has, so `--config=ci-macos` runs them on the macOS CI runner and on any developer's Mac |
| Layer 4: native Windows | Tests with `target_compatible_with = ["@platforms//os:windows"]`. `powershell.exe` and `pwsh` come from the host, tagged `requires-pwsh` |
| Layer 5: release checks (real network) | `tags = ["manual", "requires-network"]`, run only by the release workflow |

## Test selection: tags and CI configs

Five tags are defined and used in exactly this file and in [test-strategy.md](../distribution/test-strategy.md),
plus `manual` on the Layer 5 targets, which keeps them out of wildcard expansion:

- `requires-docker` — needs a Docker daemon. Layer 2.
- `requires-shellcheck` — needs `shellcheck` on the host. Layer 1b lint on Linux.
- `requires-pwsh` — needs `pwsh` (or `powershell.exe`) on the host. Layer 1b lint and Layer 4 lanes on Windows.
- `requires-macos` — installs natively on a Mac. Layer 3.
- `requires-network` — reaches the network. Layer 5 and `installgen validate`, release checks only.

`.bazelrc` excludes them by default (`build --build_tag_filters=...` and `test --test_tag_filters=...`),
so plain `./bazelw test //...` is hermetic and passes on a dev machine with no extra tools. CI passes
`--config=ci` for the shared settings (lockfile check, color, timestamps) plus a per-runner config that
re-enables only what the runner has — `--config=ci-linux` on the Linux runners (re-enables
`requires-docker` and `requires-shellcheck`), `--config=ci-macos` on macOS (re-enables
`requires-macos`), `--config=ci-windows` on Windows
(re-enables `requires-pwsh`). `requires-network` is never re-enabled by a per-runner config — the release
workflow enables it with its own filter.

OS-specific tests also carry `target_compatible_with` (e.g. Layer 3 and 4), so a test never runs on an
OS it was not written for even when a tag is re-enabled. No other tags are used beyond the `manual`
marker on the release checks; a test that needs a tool is either tagged or is written to be skipped on
that OS.

The CI matrix is `./bazelw test --config=ci --config=ci-<os> //...` on the runner that matches each
target (`ubuntu-24.04`, `ubuntu-24.04-arm`, `macos-15`, `windows-2025`, `windows-11-arm`), each with the
tests compatible with it. The Rust unit tests run on all five; the container and native lanes run only
where they apply. The lockfile check (`common:ci --lockfile_mode=error`) applies to every runner
through `--config=ci`.

### The generator: Rust binary, not a Starlark rule

The generator is a Rust binary (`//cli/installgen`), and the Bazel side is a thin rule that passes
the templates, the render version (`dist/install/release/version.txt`, or `<major>-dev` before the
first release, with the major from `cli/VERSION`), and the module table to its `render` mode. It
never reads `//cli:effective_version`. The alternative — a
Starlark/shell macro that renders the scripts — was dropped: the render logic is real (escaping
literals for shell and PowerShell, rejecting bad module tables, checking placeholders, enforcing
ASCII), it has unit tests, and it renders from the committed release version, not the core's. One
language for both binaries, one set of tests, one Bazel target graph. A ShellRule would duplicate that
logic in a second language and be untestable.

The `validate` mode — given the release archives, checking size, SHA-256, `path` existence, and the
license id — is separate, release-time, and runs in the release workflow as a manual Bazel target
tagged `manual` + `requires-network`.

### The core

The pinned Rust toolchain is recorded in `cli/rust-toolchain.toml` and in `MODULE.bazel` through
`rules_rust`; the deliberate-bump rule is defined in [rust.md](../cli/rust.md) and applies here too —
a toolchain bump is one PR that bumps both, with the `Cargo.lock` re-checked in the same PR.

Add Rust to the root module (versions current on 2026-12-06):

```starlark
bazel_dep(name = "rules_rust", version = "...")
rust_toolchains = use_extension("@rules_rust//rust:extensions.bzl", "rust")
crate = use_extension("@rules_rust//crate_universe:extensions.bzl", "crate")
crate.from_cargo(
    name = "crates",
    cargo_lockfile = "//cli:Cargo.lock",
    manifests = ["//cli:Cargo.toml"],
)
use_repo(crate, "crates")
```

Crate Universe resolves dependencies from the Cargo workspace and its committed lockfile.
Use the repin procedure for the selected `rules_rust` version through `./bazelw`. See
[rust.md](../cli/rust.md) for the five targets and static musl requirements.

- In IntelliJ IDEA, open the repository with the JetBrains Rust plugin; the `cli/` workspace builds
  with plain `cargo test`.
- `MODULE.bazel.lock` stays committed and is checked by `--config=ci`.

## How CI builds the archives

Each of the five runners (`ubuntu-24.04`, `ubuntu-24.04-arm`, `macos-15`, `windows-2025`,
`windows-11-arm`) builds the one target it matches, `//cli/redvig`, from the shared def with the
runner's own triple (the musl static triple on Linux, the stock triple on macOS and Windows). The
same target builds all five archives; the triple comes from the toolchain configured for the runner
(see [rust.md](../cli/rust.md)).

CI appends a unique, path-safe suffix to the base major in `cli/VERSION` once per candidate. Each
runner uses that full version in the binary and archive name and uploads the archive as a workflow
artifact. The archive contains the binary at its root, `LICENSE`, `NOTICE`, and `THIRD-PARTY-NOTICES.txt`
generated from `/licenses`. The release workflow saves the full version as `dist/install/release/version.txt` in
the publication commit for subsequent Pages builds.

CI checks the format of each binary, static on Linux, with `tools/release/binary_format.py`
([rust.md](../cli/rust.md), § Binary), and runs it with `tools/release/try_core.py`. The release workflow does the same
with the packed archives ([release-process.md](../distribution/release-process.md)).

### macOS on Linux

GitHub's macOS runners can take hours to start, so the release workflow builds the macOS core on
`ubuntu-24.04`, with `--platforms=//platforms:macos_aarch64_zig`. Rust compiles for macOS on any system; only
the link needs descriptions of Apple's system libraries, and the license of Apple's SDK does not allow it on
Linux. Zig has its own. `hermetic_cc_toolchain` downloads Zig by hash, and `//tools/zig` adds two small things: a
description of `libiconv`, and a patch that drops a linker flag which Zig rejects. No code of Zig gets into the
binary.

The result has the ad-hoc signature that Apple silicon requires, and declares macOS 13 as its minimum. CI builds
it on every change (`macos-on-linux`), and a separate job of the release runs it on a real Mac. Everything else
stays as it was: builds on a Mac use Xcode's linker, Windows is built on Windows with MSVC, and Linux with musl.

## The JVM

The IntelliJ plugin is the first JVM code. `MODULE.bazel` adds `rules_java`, `rules_kotlin`, and
`rules_jvm_external`:

- Maven jars go into the `@jvm` repository (not `@maven`, which other modules also add to). They are
  locked with hashes in `maven_install.json`. After changing `maven.install`, run
  `REPIN=1 ./bazelw run @jvm//:pin` and commit the lock file.
- IntelliJ Platform modules come from `https://www.jetbrains.com/intellij-repository/releases`, at the
  build in `INTELLIJ_BUILD`. They are about 110 jars: compile-only, never packaged.
- `.bazelrc` uses a JDK 21 that Bazel downloads (`remotejdk_21`), not the machine's `JAVA_HOME`.
- `//tools/kotlin:toolchain` sets Kotlin API and language version 2.3 and JVM target 21, so the plugin
  uses nothing newer than the oldest IDE it supports.
- In IntelliJ IDEA, open the repository with the JetBrains Bazel plugin.

## CI

- `.github/workflows/ci.yml` (as committed, on this branch) runs `./bazelw test --config=ci //...` on
  `ubuntu-latest` only. The first implementation PR must rewrite it as the five-runner matrix above,
  with `--config=ci --config=ci-<os>` on each runner, the archive build and upload of the section
  above, and the Layer 5-free hermetic default. Until then, the specs describe the target state.
- `.github/workflows/pages.yml` builds and tests `//website/...` from `main` and publishes
  `bazel-bin/website/site/`. Deploying installers also requires Layer 5 to pass for the exact
  publication commit ([release-process.md](../distribution/release-process.md)).
- The release workflow runs the explicit Layer 5 targets, tagged `manual` and `requires-network`,
  for archive validation and signature compatibility. Pages runs the same checks on the commit it
  deploys (`tools/release/check.sh`).
- Both workflows use `bazel-contrib/setup-bazel` only for its caches (Bazelisk, disk, and repository
  caches). The build itself still goes through `./bazelw`.
- `ci.yml` and `ide.yml` also use the remote cache, see below. `release.yml` and `pages.yml` do not: what we publish is not
  built from the outputs of other workflows.

## Remote cache

[BuildFetch](https://buildfetch.com/docs/buildfetch-cache/bazel-remote-caching) keeps the results of actions and tests for
CI and for our machines. The settings are in `.bazelrc`.

- **To read**, put `common --config=cache-read` into `user.bazelrc` (git-ignored), or run `tools/remote_cache.sh` once in a
  new clone. The token in `.bazelrc` can only read. It is not on by default, so that each clone of this public repository does not
  use up the limits of the cache.
- **To write**, run `tools/remote_cache.sh` with the token in `BUILDFETCH_TOKEN`. CI has it as a secret of the repository.
  It must never be in a commit or in a log. GitHub gives secrets to no pull request from a fork: those only read.
- When the cache cannot be reached, Bazel builds as without it.
