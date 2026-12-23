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
| [autocfg.cdx.json](autocfg.cdx.json) | autocfg 1.5.2 (Automatic cfg for Rust compiler features) | Apache-2.0 OR MIT | `build-tool` |
| [block-buffer.cdx.json](block-buffer.cdx.json) | block-buffer 0.12.3 (Buffer types for block processing of data) | MIT OR Apache-2.0 | `bundled` |
| [cfg-if.cdx.json](cfg-if.cdx.json) | cfg-if 1.0.5 (A macro to ergonomically define an item depending on a large number of #[cfg] parameters) | MIT OR Apache-2.0 | `bundled` |
| [cmov.cdx.json](cmov.cdx.json) | cmov 0.5.4 (Conditional move CPU intrinsics which are guaranteed on major platforms (ARM32/ARM64…) | Apache-2.0 OR MIT | `bundled` |
| [cpufeatures.cdx.json](cpufeatures.cdx.json) | cpufeatures 0.3.2 (Lightweight runtime CPU feature detection for aarch64, loongarch64, and x86/x86_64…) | MIT OR Apache-2.0 | `bundled` |
| [crypto-common.cdx.json](crypto-common.cdx.json) | crypto-common 0.2.2 (Common traits used by cryptographic algorithms) | MIT OR Apache-2.0 | `bundled` |
| [ctutils.cdx.json](ctutils.cdx.json) | ctutils 0.4.9 (Constant-time utility library with selection and equality testing support targeting…) | Apache-2.0 OR MIT | `bundled` |
| [curve25519-dalek.cdx.json](curve25519-dalek.cdx.json) | curve25519-dalek 5.1.0 (A pure-Rust implementation of group operations on ristretto255 and Curve25519) | BSD-3-Clause | `bundled` |
| [curve25519-dalek-derive.cdx.json](curve25519-dalek-derive.cdx.json) | curve25519-dalek-derive 0.1.1 (curve25519-dalek Derives) | MIT OR Apache-2.0 | `build-tool` |
| [digest.cdx.json](digest.cdx.json) | digest 0.11.3 (Traits for cryptographic hash functions and message authentication codes) | MIT OR Apache-2.0 | `bundled` |
| [ed25519.cdx.json](ed25519.cdx.json) | ed25519 3.0.0 (Edwards Digital Signature Algorithm (EdDSA) over Curve25519 (as specified in RFC…) | Apache-2.0 OR MIT | `bundled` |
| [ed25519-dalek.cdx.json](ed25519-dalek.cdx.json) | ed25519-dalek 3.0.0 (Fast and efficient ed25519 EdDSA key generations, signing, and verification in pure Rust) | BSD-3-Clause | `bundled` |
| [fiat-crypto.cdx.json](fiat-crypto.cdx.json) | fiat-crypto 0.3.0 (Fiat-crypto generated Rust) | MIT OR Apache-2.0 OR BSD-1-Clause | `bundled` |
| [hybrid-array.cdx.json](hybrid-array.cdx.json) | hybrid-array 0.4.16 (Hybrid typenum-based and const generic array types designed to provide the…) | MIT OR Apache-2.0 | `bundled` |
| [keccak.cdx.json](keccak.cdx.json) | keccak 0.2.4 (Pure Rust implementation of the Keccak sponge functions) | Apache-2.0 OR MIT | `bundled` |
| [libc.cdx.json](libc.cdx.json) | libc 0.2.192 (Raw FFI bindings to platform libraries like libc) | MIT OR Apache-2.0 | `bundled` |
| [ml-dsa.cdx.json](ml-dsa.cdx.json) | ml-dsa 0.1.3 (Pure Rust implementation of ML-DSA (formerly known as CRYSTALS-Dilithium) as described…) | Apache-2.0 OR MIT | `bundled` |
| [module-lattice.cdx.json](module-lattice.cdx.json) | module-lattice 0.2.7 (Functionality shared between the `ml-kem` and `ml-dsa` crates, including linear…) | Apache-2.0 OR MIT | `bundled` |
| [num-traits.cdx.json](num-traits.cdx.json) | num-traits 0.2.19 (Numeric traits for generic mathematics) | MIT OR Apache-2.0 | `bundled` |
| [rustc_version.cdx.json](rustc_version.cdx.json) | rustc_version 0.4.1 (A library for querying the version of a installed rustc compiler) | MIT OR Apache-2.0 | `build-tool` |
| [semver.cdx.json](semver.cdx.json) | semver 1.0.28 (Parser and evaluator for Cargo's flavor of Semantic Versioning) | MIT OR Apache-2.0 | `build-tool` |
| [sha2.cdx.json](sha2.cdx.json) | sha2 0.11.3 (Pure Rust implementation of the SHA-2 hash function family including SHA-224, SHA-256…) | MIT OR Apache-2.0 | `bundled` |
| [shake.cdx.json](shake.cdx.json) | shake 0.1.0 (Implementation of the SHAKE family of extendable-output functions (XOFs)) | MIT OR Apache-2.0 | `bundled` |
| [signature.cdx.json](signature.cdx.json) | signature 3.0.0 (Traits for cryptographic signature algorithms (e.g) | Apache-2.0 OR MIT | `bundled` |
| [sponge-cursor.cdx.json](sponge-cursor.cdx.json) | sponge-cursor 0.1.0 (Cursor for sponge-based absorption and squeezing) | MIT OR Apache-2.0 | `bundled` |
| [subtle.cdx.json](subtle.cdx.json) | subtle 2.6.1 (Pure-Rust traits and utilities for constant-time cryptographic implementations) | BSD-3-Clause | `bundled` |
| [syn-2.cdx.json](syn-2.cdx.json) | syn 2.0.119 (Parser for Rust source code) | MIT OR Apache-2.0 | `build-tool` |
| [typenum.cdx.json](typenum.cdx.json) | typenum 1.20.1 (Typenum is a Rust library for type-level numbers evaluated at compile time) | MIT OR Apache-2.0 | `bundled` |
| [rust.cdx.json](rust.cdx.json) | Rust 1.99.1 (pinned via rules_rust 0.75.0), the toolchain that builds the redvig CLI | MIT OR Apache-2.0 | `bundled`, `build-tool` |
| [rules_rust.cdx.json](rules_rust.cdx.json) | rules_rust 0.75.0 (Bazel rules for Rust) | Apache-2.0 | `build-tool` |
| [runfiles.cdx.json](runfiles.cdx.json) | runfiles 0.3.0 (runfiles lookup for Rust tests), the CLI integration test's binary resolution | Apache-2.0 | `build-tool` |
| [mcp-steroid.cdx.json](mcp-steroid.cdx.json) | [JetBrains/mcp-steroid](https://github.com/JetBrains/mcp-steroid) v0.102, our previous version (the Kotlin/MCP core: launcher, PATH and guard logic adapted from `BinLauncher.kt`) | Apache-2.0 | `derived-source` |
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
