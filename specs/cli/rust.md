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
├── VERSION             the base major version (`MAJOR`), one line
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
- `VERSION` is the base major only. CI provides the effective full release version as a separate
  build input, using the same unique, path-safe opaque value on every runner. CI persists that value
  in `dist/install/release/version.txt` in the release commit for later site builds. Local builds use
  `<major>-dev` when no CI value is provided. Bazel takes the suffix as `--//cli:version_suffix` (CI
  passes `<run_number>.<run_attempt>-g<sha12>`, giving `<major>.<suffix>`) and release eligibility as
  `--//cli:release`; `//cli:effective_version` is what the core reads. Release eligibility is an
  explicit build input and is independent of the version label.
- The generator never reads `//cli:effective_version`. Its **render version** comes from the
  committed file `dist/install/release/version.txt`, and is `<major>-dev` (the major from
  `cli/VERSION`) while that file does not exist. A release writes the file before rendering ([release-process.md](../distribution/release-process.md)),
  so the release, Pages, and `//dist/install:release_match_test` render the same bytes from the same
  commit, whatever flags a local build or CI passes.

## Targets

Linux builds are static musl, so they run on any distro. macOS links only system libraries, using
the stock toolchain. Windows builds use the stock MSVC toolchain with the C runtime linked
statically (`-C target-feature=+crt-static`), so `redvig.exe` needs no Visual C++ redistributable;
the archive check reads the PE import table and fails on `vcruntime*.dll`, `msvcp*.dll`, or
`api-ms-win-crt-*.dll`.

| Target | Rust triple | Distribution |
|---|---|---|
| Linux x86_64 | `x86_64-unknown-linux-musl` | `redvig-<version>-linux-x64.tar.gz` |
| Linux aarch64 | `aarch64-unknown-linux-musl` | `redvig-<version>-linux-arm64.tar.gz` |
| Windows x86_64 | `x86_64-pc-windows-msvc` | `redvig-<version>-windows-x64.zip` |
| Windows aarch64 | `aarch64-pc-windows-msvc` | `redvig-<version>-windows-arm64.zip` |
| macOS aarch64 | `aarch64-apple-darwin` | `redvig-<version>-macos-arm64.tar.gz` |

No Intel macOS. The OS/arch pairs are exactly the platform ids in [../distribution/modules.md](../distribution/modules.md).

Each archive holds the binary (`redvig` / `redvig.exe`, at the archive root), `LICENSE`, `NOTICE`, and
`THIRD-PARTY-NOTICES.txt` (generated from `licenses/`, [../distribution/release-process.md](../distribution/release-process.md)).
Archives are unpacked as they are, so the module `path` is the binary's relative name.

## Binary

- Release profile: `lto = "fat"`, `codegen-units = 1`, `strip = "symbols"`, `opt-level = 3`. The
  `strip_level` of every toolchain in `MODULE.bazel` sets the stripping; it does not rely on a default.
- `tools/release/binary_format.py` checks a built core: CI runs it on each platform's binary, and a release runs
  it on the packed archives. It reads the format itself, so it checks every platform on any machine.

| | Allowed | Refused |
|---|---|---|
| ELF | Static, or static-pie with `.dynsym`, which it relocates itself with | `.symtab`, `.debug*`, a dynamic loader, any shared library |
| Mach-O | The undefined symbols that the loader binds, `__mh_execute_header`, and `_rust_eh_personality`, which Zig's linker exports; `libSystem`, `libiconv`, `libc++`; a valid ad-hoc signature | Any other symbol, `__DWARF`, another library, a signature that does not match the bytes |
| PE | The name of the `.pdb` file; the system DLLs in the script | A COFF symbol table, `.debug*`, another DLL, such as the C runtime |
- A build's `--version` output and archive name use the same effective version input; a test asserts
  they agree.

## Dependencies

Few, and each one needs a `licenses/<id>.cdx.json` ([../distribution/licenses.md](../distribution/licenses.md))
before the code that uses it is merged. Expected candidates, each with a reason:

- `clap` — the command surface of [README.md](README.md) (or nothing: a hand-rolled parser is fine
  and dependency-free — the choice is made in the first implementation PR and recorded here).
- `serde_json` — the MCP frames and the JSON-RPC answers.
- `ml-dsa`, `ed25519-dalek`, and `sha2` (RustCrypto and dalek, pure Rust) — native verification of the
  hybrid `ssh-mldsa44-ed25519` signatures of [../distribution/signing.md](../distribution/signing.md).
  OpenSSH's own test vector is in `cli/redvig/testdata/openssh/`. Never fall back to Ed25519 alone.

- `tree-sitter` and a crate for each language — the parsers of [symbols.md](symbols.md). They are the only C code
  in the core. Bazel compiles it with the toolchain of the target, not the build scripts of the crates; it needs
  the headers of the C library and nothing else, also on macOS.

There is no HTTP or TLS crate: the updater downloads with the system's `curl`, as the install scripts
do ([../distribution/updates.md](../distribution/updates.md)). A Rust TLS stack would bring C and
assembly code to every target and its own certificate store, for bytes that the signature protects.

Anything else needs a PR that names it, its license, why the above is not enough, and its
CycloneDX file. No async runtime, no framework, no build-time crate that reaches the network.
Dev-only dependencies (e.g. test helpers) are allowed and still need a file.

## BUILD

- Bazel: `rules_rust` with a pinned toolchain and `crate_universe` for the crates, from the
  committed `Cargo.lock`. `MODULE.bazel.lock` stays committed. See [../build/bazel.md](../build/bazel.md).
- The musl static builds need a static musl toolchain provided by Bazel (or a pinned `musl-gcc`); the
  exact wiring is part of the implementation PR, not this spec.
- CI builds the binary once per target with `./bazelw` (not `cargo`) — one runner per triple (the
  release builds macOS on Linux: [../build/bazel.md](../build/bazel.md), § macOS on Linux),
  the same `//cli/redvig` target — packages the archive (name and contents as above), and uploads it
  as a workflow artifact. The runner matrix and upload step are in [../build/bazel.md](../build/bazel.md).
