# Third-party licenses

One file per third-party component: `<id>.cdx.json`, a CycloneDX 1.6 JSON BOM that describes the
component in `metadata.component` and carries the full license text. The format and the rules are in
[specs/distribution/licenses.md](../specs/distribution/licenses.md). Later, the SBOM and
`THIRD-PARTY-NOTICES.txt` will be generated from these files.

| File | Component | License | Usage |
| --- | --- | --- | --- |
| [inter-tight.cdx.json](inter-tight.cdx.json) | Inter Tight 5.3.1 (Fontsource), the site's sans-serif font | OFL-1.1 | `website` |
| [geist-mono.cdx.json](geist-mono.cdx.json) | Geist Mono 1.9.2, the site's monospace font | OFL-1.1 | `website` |
| [itoa.cdx.json](itoa.cdx.json) | itoa 1.0.19 (integer to string, used by serde_json) | MIT OR Apache-2.0 | `bundled` |
| [memchr.cdx.json](memchr.cdx.json) | memchr 2.8.4 (byte search, used by serde_json) | Unlicense OR MIT | `bundled` |
| [proc-macro2.cdx.json](proc-macro2.cdx.json) | proc-macro2 1.0.107 (the proc-macro support behind serde_derive) | MIT OR Apache-2.0 | `build-tool` |
| [quote.cdx.json](quote.cdx.json) | quote 1.0.47 (quasi-quoting macros, behind serde_derive) | MIT OR Apache-2.0 | `build-tool` |
| [ryu.cdx.json](ryu.cdx.json) | ryu 1.0.23 (float to string, used by serde_json) | Apache-2.0 OR BSL-1.0 | `bundled` |
| [serde.cdx.json](serde.cdx.json) | serde 1.0.229 (the serialization framework), the `redvig mcp` stub | MIT OR Apache-2.0 | `bundled` |
| [serde_core.cdx.json](serde_core.cdx.json) | serde_core 1.0.229 (the traits behind serde), the `redvig mcp` stub | MIT OR Apache-2.0 | `bundled` |
| [serde_derive.cdx.json](serde_derive.cdx.json) | serde_derive 1.0.229 (derive helpers behind serde), the `redvig mcp` stub | MIT OR Apache-2.0 | `bundled` |
| [serde_json.cdx.json](serde_json.cdx.json) | serde_json 1.0.146 (JSON frames for MCP) | MIT OR Apache-2.0 | `bundled` |
| [syn.cdx.json](syn.cdx.json) | syn 3.0.10 (parser, behind serde_derive) | MIT OR Apache-2.0 | `build-tool` |
| [unicode-ident.cdx.json](unicode-ident.cdx.json) | unicode-ident 1.0.27 (XID start/continue, behind proc-macro2 and syn) | (MIT OR Apache-2.0) AND Unicode-3.0 | `build-tool` |
| [rust.cdx.json](rust.cdx.json) | Rust 1.99.1 (pinned via rules_rust 0.75.0), the toolchain that builds the redvig CLI | MIT OR Apache-2.0 | `bundled`, `build-tool` |
| [rules_rust.cdx.json](rules_rust.cdx.json) | rules_rust 0.75.0 (Bazel rules for Rust) | Apache-2.0 | `build-tool` |
| [runfiles.cdx.json](runfiles.cdx.json) | runfiles 0.3.0 (runfiles lookup for Rust tests), the CLI integration test's binary resolution | Apache-2.0 | `build-tool` |
<<<<<<< HEAD
=======
| [devrig.cdx.json](devrig.cdx.json) | devrig 0.79.6 (our previous version), the signing/update logic and launcher scripts are adapted from it | Apache-2.0 | `derived-source` |
>>>>>>> f6aec22 (Licenses: mcp-steroid BOM + exact devrig version + build-tool relabel)
| [mcp-steroid.cdx.json](mcp-steroid.cdx.json) | mcp-steroid 0.102 (the Kotlin/MCP core: launcher, PATH and guard logic adapted from `BinLauncher.kt`) | Apache-2.0 | `derived-source` |
| [toolchains_musl.cdx.json](toolchains_musl.cdx.json) | toolchains_musl 0.2.0 (Bazel rules for static musl toolchains), the Linux static-binary build | Apache-2.0 | `build-tool` |
| [musl.cdx.json](musl.cdx.json) | musl 1.2.3 (the libc statically linked into the Linux redvig binary) | MIT | `bundled` |
| [llvm.cdx.json](llvm.cdx.json) | LLVM 23.1.1 (compiler-rt builtins and libunwind, bundled by the pinned Rust toolchain) | Apache-2.0 with LLVM exception | `bundled`, `build-tool` |
| [rules_shell.cdx.json](rules_shell.cdx.json) | rules_shell 0.10.0 (Bazel rules for POSIX sh scripts: `sh_test` etc.), the shell tests | Apache-2.0 | `build-tool` |
| [bazelisk.cdx.json](bazelisk.cdx.json) | Bazelisk 1.31.0 (the Bazel launcher downloaded by `bazelw`) | Apache-2.0 | `build-tool` |
| [bazel.cdx.json](bazel.cdx.json) | Bazel 9.3.3 (the pinned build system in `.bazelversion`) | Apache-2.0 | `build-tool` |
| [hugo.cdx.json](hugo.cdx.json) | Hugo 0.169.0 (the pinned release binary that builds redvig.dev) | Apache-2.0 | `build-tool` |
| [setup-bazel.cdx.json](setup-bazel.cdx.json) | setup-bazel 0.19.2 (bazel-contrib/setup-bazel, the CI/Pages cache action) | Apache-2.0 | `build-tool` |

`//licenses:cdx_test` checks that every file here parses as CycloneDX 1.6 and carries the required
content (name, version, supplier, copyright, purl if present, website link, full license text,
`redvig:license-expression` and `redvig:usage`). `//website:site_test` checks that every font redvig.dev
serves has its license text beside it and a file here whose SHA-256 matches the served font.
