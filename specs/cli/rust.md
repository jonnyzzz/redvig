# The redvig Rust core

The `redvig` core binary is Rust. This file defines the language, the build, the targets, and the
rules for what the code may depend on. The CLI surface is [README.md](README.md); the distribution
rules are [../distribution/](../distribution/).

## Language

- **Rust, edition 2024.** Edition 2024 needs Rust 1.85+, so that is the floor. The repo does not
  promise a separate MSRV: the pinned toolchain (below) is also the minimum.
- **One pinned toolchain**, recorded in `cli/rust-toolchain.toml` and in `MODULE.bazel` through
  `rules_rust`. Never a floating `stable`. Bumping it is a deliberate PR that bumps both, with the
  `Cargo.lock` re-checked in the same PR.
- **No unsafe.** No `unsafe` blocks, ever, without a comment that says why and without review.
- **No `unwrap`/`panic` in the path of an expected error.** Errors are returned; a crash is a bug.
  `install redvig` is the one place where a fatal error is acceptable, and it prints one line and
  exits `1`.

## Layout

```
cli/
├── Cargo.toml          the workspace root (members below)
├── Cargo.lock          committed; crates come from here
├── VERSION             the release version, `MAJOR.MINOR.PATCH`, one line
├── rust-toolchain.toml the pinned toolchain
├── redvig/             the core binary (a `bin` crate)
│   ├── Cargo.toml
│   └── src/main.rs …
├── installgen/         the install-script generator (a `bin` crate): `render` mode (pure — what the
│                       Bazel `install_scripts` rule runs) and `validate` mode (release-time — checks
│                       the archives)
│   ├── Cargo.toml
│   └── src/main.rs …
└── testing/            the test-only fake cores (`//cli/testing:fake_core_sh` — a POSIX `sh` script
                        named `redvig`; `//cli/testing:fake_core` — a Rust binary named `redvig.exe`
                        for Windows script lanes): prints arguments and environment, exits with the
                        code in `REDVIG_FAKE_CORE_EXIT`
```

- `cli/redvig` is the core: the CLI of the [README.md](README.md) and the distribution rules (the
  launcher writer, `install redvig`, the updater, the signature verifier, the MCP stub).
- `cli/installgen` renders `install.sh` and `install.ps1` from the templates in `dist/install/`
  (the `render` mode; see [../build/bazel.md](../build/bazel.md)) and validates the release archives
  (the `validate` mode). It shares nothing but the templates with the core; it has its own unit
  tests — `render` against real templates, `validate` against the fixture archives committed under
  `cli/installgen/testdata/` and the `modules.json` manifest in that directory.
- A `Cargo.toml` workspace always exists, so `cargo test` works for developers without Bazel. Bazel
  is still the root build: `./bazelw` is the only way to build or test in CI.
- The `VERSION` file is read at build time, never at run time, and never hand-copied into sources:
  `cli/redvig/src/version.rs` does `const VERSION: &str = include_str!("../../VERSION");`. The generator
  reads the same file for `install-scripts.md`'s header line.

## Targets

Linux builds are static musl, so they run on any distro. macOS and Windows are dynamic and use the
stock toolchain of the platform.

| Target | Rust triple | Distribution |
|---|---|---|
| Linux x86_64 | `x86_64-unknown-linux-musl` | `redvig-<version>-linux-x64.tar.gz` |
| Linux aarch64 | `aarch64-unknown-linux-musl` | `redvig-<version>-linux-arm64.tar.gz` |
| Windows x86_64 | `x86_64-pc-windows-msvc` | `redvig-<version>-windows-x64.zip` |
| Windows aarch64 | `aarch64-pc-windows-msvc` | `redvig-<version>-windows-arm64.zip` |
| macOS aarch64 | `aarch64-apple-darwin` | `redvig-<version>-macos-arm64.tar.gz` |

No Intel macOS. The OS/arch pairs are exactly the platform ids in [../distribution/modules.md](../distribution/modules.md).

Each archive holds the binary (`redvig` / `redvig.exe`, at the archive root) and
`THIRD-PARTY-NOTICES.txt` (generated from `licenses/`, [../distribution/release-process.md](../distribution/release-process.md)).
Archives are unpacked as they are, so the module `path` is the binary's relative name.

## Binary

- Release profile: `lto = "fat"`, `codegen-units = 1`, `strip = "symbols"`, `opt-level = 3`.
- Static check: the Linux archives are static (no shared-library references). This is asserted in CI
  (`ldd` / `file` on the unpacked binary, see [../build/bazel.md](../build/bazel.md) § How CI builds the
  archives) and in the release checks (Layer 5, [../distribution/test-strategy.md](../distribution/test-strategy.md)).
- A release build's `--version` output and the archive name both come from `VERSION`; a test asserts
  they agree.

## Dependencies

Few, and each one needs a `licenses/<id>.cdx.json` ([../distribution/licenses.md](../distribution/licenses.md))
before the code that uses it is merged. Expected candidates, each with a reason:

- `clap` — the command surface of [README.md](README.md) (or nothing: a hand-rolled parser is fine
  and dependency-free — the choice is made in the first implementation PR and recorded here).
- `serde_json` — the MCP frames and the JSON-RPC answers.
- `ed25519-dalek` (or `ring`) — the `SSHSIG` verification of [../distribution/signing.md](../distribution/signing.md).
- `ureq` (with rustls) or `minreq` — the updater's HTTPS, pinned and synchronous; no tokio/async.

Anything else needs a PR that names it, its license, why the above is not enough, and its
CycloneDX file. No async runtime, no framework, no build-time crate that reaches the network.
Dev-only dependencies (e.g. test helpers) are allowed and still need a file.

## BUILD

- Bazel: `rules_rust` with a pinned toolchain and `crate_universe` for the crates, from the
  committed `Cargo.lock`. `MODULE.bazel.lock` stays committed. See [../build/bazel.md](../build/bazel.md).
- The musl static builds need a static musl toolchain provided by Bazel (or a pinned `musl-gcc`); the
  exact wiring is part of the implementation PR, not this spec.
- CI builds the binary once per target with `./bazelw` (not `cargo`) — one native runner per triple,
  the same `//cli/redvig` target — packages the archive (name and contents as above), and uploads it
  as a workflow artifact. The runner matrix and upload step are in [../build/bazel.md](../build/bazel.md).
