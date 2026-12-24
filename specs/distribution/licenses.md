# Licenses: the `/licenses` folder

Every third-party component has **one file** in `/licenses`, whatever its license requires:
`licenses/<id>.cdx.json`, a CycloneDX 1.6 JSON BOM describing that one component in
`metadata.component`.

## Which components

Anything third-party that we ship, that our install scripts download, whose code we copied or adapted,
that our build and release use, or that redvig.dev serves. Code we wrote ourselves, including our own
earlier private projects, needs no file.

## Required content

- `name`, exact `version`, `supplier.name`, `purl` if one exists, `copyright`, and an `externalReferences`
  website link.
- `licenses`: one entry per license, with the SPDX `id` (or `name`) and the **full license text** in
  `text.content`. The SPDX expression goes in the property `redvig:license-expression`.
- Properties: `redvig:usage` (`bundled`, `downloaded`, `derived-source`, `build-tool`, or `website`;
  repeat the property if several apply), and `redvig:notice` with the upstream NOTICE text if there is
  one.

## Rules

- The change that adds, upgrades, or removes a component also adds, updates, or removes its file.
- Copied or adapted files keep their upstream copyright header and say they were modified.
- Every release ships `THIRD-PARTY-NOTICES.txt` generated from all `bundled`, `downloaded`, and
  `derived-source` files, by `tools/licenses/notices.py`.
- `//licenses:cdx_test` checks every file against the CycloneDX 1.6 schema, pinned in `MODULE.bazel` and read
  offline, and for the content above. `installgen validate` checks that every third-party module in a release has a
  `license` id with a matching file.
- `//licenses:inventory_test` compares the files with what the build uses, below. A component without a file, a
  file for another version, a file that nothing uses, and a shipped component marked only as `build-tool` all fail,
  with the name, the version, and the user of the component.

## Where the inventory comes from

| Source | Components |
|---|---|
| What `//cli:redvig` links on the platform of the test; CI runs it on all of them | Crates that must be marked as shipped |
| `cli/Cargo.lock` | All crates, for the build and the tests too |
| `MODULE.bazel`, `tools/hugo/extensions.bzl`, `.bazelversion`, `bazelw`, `bazelw.cmd` | Direct Bazel modules, the Rust toolchain, and every download from GitHub |
| `maven_install.json` | One file for the IntelliJ Platform with the libraries under it; one for every other JAR |
| `.github/workflows/` | Every action. A tag such as `v7` stands for all 7.x.y, and the file names the one it stood for when we checked |
| `intellij/smoke/ides.txt` | The current IDE |
| A list in `licenses/inventory.rs` | musl, LLVM, Kotlin, the JDK, Zig, OpenSSH, MCP Steroid: nothing in the build names their versions, so check them by hand when the toolchain that brings them changes |

Without a file, because nothing of them is in a distribution: the Bazel modules under our direct ones, the
Docker images of tests and of the signing, and what the machine or GitHub's runner has, such as Python, tar, the
compilers of Xcode and Visual Studio, and the actions' own dependencies. `//website:site_test` covers the fonts.

## What each distribution carries

Our own license is [LICENSE](../../LICENSE). [NOTICE](../../NOTICE) names redvig and the code that we adapted, with the
upstream notice word for word. All of these are readable offline, where redvig is installed.

| Distribution | Files |
|---|---|
| The five core archives and the two of the IDE module | `LICENSE`, `NOTICE`, and `THIRD-PARTY-NOTICES.txt` at the root; `~/.redvig/binaries/` keeps them |
| `redvig.jar` and `redvig-runtime.jar`, so also `redvig-intellij.zip` and what `redvig ide install` copies | `META-INF/LICENSE` and `META-INF/NOTICE`. The JARs hold our code and the adapted code only, and bundle no library |
| The binaries that the CI workflow uploads | The files of a core archive |

All archives have the same `THIRD-PARTY-NOTICES.txt`: it lists what is in any of them. The artifacts that the jobs of the release
workflow hand to each other are not distributions.

`tools/release/check_archives.py` checks the archives and the JARs in them, `//intellij:tests` the plugin's ZIP, and
`//intellij:install_test` an installed plugin.

## First entries

- `mcp-steroid`, our previous version, from [JetBrains/mcp-steroid](https://github.com/JetBrains/mcp-steroid)
  (Apache-2.0, with its NOTICE), usage `derived-source`: the install templates, launcher, and update
  logic are adapted from it. The file names JetBrains as the supplier, pins the upstream release tag
  it was adapted from in `version` and `purl` (`pkg:github/JetBrains/mcp-steroid@<tag>`), links the
  repository, and carries the upstream NOTICE verbatim in `redvig:notice`.
- The Rust dependencies of the first release (see [../cli/rust.md](../cli/rust.md) for the list), each
  with the `usage: bundled` file.
- The components our build and release use, each with the `usage: build-tool` file: the pinned Hugo
  release binary (`tools/hugo/extensions.bzl`), `rules_rust`, `crate_universe`, the pinned Rust
  toolchain, `rules_shell`, Bazelisk and Bazel, the toolchain wrapper (`bazelw`),
  `bazel-contrib/setup-bazel` (used by CI and Pages), and the pinned OpenSSH 10.6p2 or later release
  signing tool.
