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

What the machine needs: `sh`, `curl` or `wget`, and `sha256sum` or `shasum`. No Docker, no Hugo, no
JDK, no Rust. The toolchain is pinned and fetched by Bazel ([rust.md](../cli/rust.md)). These are the
same tools the install scripts need ([install-scripts.md](../distribution/install-scripts.md)).

To upgrade: change `.bazelversion`. To upgrade Bazelisk: change the version and the four (plus two
Windows) hashes in the wrappers, using the `digest` values from the GitHub release.

## Layout

```
MODULE.bazel           Bazel modules (bzlmod; Bazel 9 has no WORKSPACE)
MODULE.bazel.lock      resolved module graph, committed; CI fails when stale (--config=ci)
.bazelrc               shared flags; machine flags go in user.bazelrc (git-ignored)
BUILD.bazel            the root package
tools/hugo/            Hugo toolchain: pinned binaries (extensions.bzl), rules (defs.bzl), action script
website/BUILD.bazel    //website:site, //website:site_test, //website:dev
cli/                   Rust workspace: redvig (the core) and installgen (the generator)
dist/templates/        install.sh / install.ps1 templates, in the generator's input graph
tools/scripts/         install scripts, their checks, and the `install_scripts` rule
```

| Target | What it does |
|---|---|
| `//website:site` | The production site as a directory, `bazel-bin/website/site/` |
| `//website:site_test` | Checks pages, `CNAME`, and assets in the built site |
| `//website:dev` | `bazel run` it for the live-reload preview (`-- PORT` to change the port) |
| `//cli/redvig` | The core binary, one per target (toolchain-pinned, static musl for Linux) |
| `//cli/redvig:test` | The Rust unit tests, one per target |
| `//cli/installgen` | The install-script generator binary |
| `//dist/scripts` | `install.sh` / `install.ps1`, rendered from `dist/templates/` by the generator |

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

Windows note: the `hugo_site` action is a POSIX `sh` script, so Windows builds need Bazel's MSYS2
`bash`, which GitHub's Windows runners have. The Windows Hugo toolchains are already registered.

## The Rust core

The [test strategy](../distribution/test-strategy.md) maps onto Bazel like this:

| Piece | Bazel shape |
|---|---|
| `render(templates, version, modules)` generator | A Rust binary target (`//cli/installgen`) and a Starlark rule `install_scripts(templates, module_table)` that calls it and checks the output |
| Rendered `install.sh` / `install.ps1` | Outputs of that rule. `//website:site` takes them as inputs, so the site always ships the scripts it was tested with |
| Layer 1: Rust unit tests, script text | `rules_rust` tests and `sh_test`, on every OS. They are hermetic and cacheable |
| Layer 1b: script lint (`sh -n`, shellcheck, PSScriptAnalyzer) | `sh_test` / `powershell` tests. `sh -n` is a plain `sh_test`; shellcheck and PSScriptAnalyzer run in CI where the tools are present, tagged `local` |
| Layer 2: container lanes (ubuntu, debian, fedora, alpine) | `sh_test` with `tags = ["requires-docker", "no-remote-exec"]` and images pinned by digest. This is where Docker belongs: the container is the thing under test. Find `docker` through a repository rule that also passes `DOCKER_HOST` and `DOCKER_CONTEXT` |
| Layer 3: native macOS | Tests with `target_compatible_with = ["@platforms//os:macos"]`. They are skipped elsewhere and run on the macOS runner |
| Layer 4: native Windows | `target_compatible_with = ["@platforms//os:windows"]`. `powershell.exe` and `pwsh` come from the host, tagged `local` |
| Layer 5: release checks (real network) | `tags = ["manual", "requires-network"]`, run only by the release workflow |

The CI matrix is `./bazelw test //...` on the runner that matches each target (`ubuntu-24.04`,
`ubuntu-24.04-arm`, `macos-15`, `windows-2025`, `windows-11-arm`), each with the tests compatible with
it. The Rust unit tests run on all five; the container and native lanes run only where they apply.

### The generator: Rust binary, not a Starlark rule

The generator is a Rust binary (`//cli/installgen`), and the Bazel side is a thin rule that passes
the templates, `VERSION`, and the module table to it. The alternative — a Starlark/shell macro that
renders the scripts — was dropped: the render logic is real (escaping literals for shell and
PowerShell, rejecting bad module tables, checking placeholders, enforcing ASCII), it has unit tests,
and it must stay in lockstep with `cli/redvig`'s version constant. One language for both binaries, one
set of tests, one Bazel target graph. A ShellRule would duplicate that logic in a second language and
be untestable.

### The core

Add Rust to the root module (versions current on 2026-12-06):

```starlark
bazel_dep(name = "rules_rust", version = "...")
bazel_dep(name = "crate_universe", version = "...")

rust_toolchains = use_extension("@rules_rust//rust:extensions.bzl", "rust")
crates = use_extension("@crate_universe//:extensions.bzl", "crate_universe")
```

Implementation note, not a pin: `rules_rust` with a pinned toolchain and `crate_universe` for the
crates from the committed `Cargo.lock` (`./bazelw run @crates//:export_lockfile` to regenerate it).
Rust crates resolve through `crate_universe`'s pinned `Cargo.lock` — the same lock file `cargo test`
uses — so the two builds cannot disagree. The musl static toolchain and the five target triples are
wired in [rust.md](../cli/rust.md); the exact musl wiring lands with the first core PR.

- In IntelliJ IDEA, open the repository with the JetBrains Rust plugin; the `cli/` workspace builds
  with plain `cargo test`.
- `MODULE.bazel.lock` stays committed and is checked by `--config=ci`.

## CI

- `.github/workflows/ci.yml` runs `./bazelw test --config=ci //...` on every push and PR, on the five
  runners above.
- `.github/workflows/pages.yml` builds and tests `//website/...` and uploads `bazel-bin/website/site/`.
- Both use `bazel-contrib/setup-bazel` only for its caches (Bazelisk, disk, and repository caches). The
  build itself still goes through `./bazelw`.
- Later, a remote cache (for example BuildBuddy, EngFlow, or `bazel-remote`) can be added with a
  `--config=remote` block in `.bazelrc`.
