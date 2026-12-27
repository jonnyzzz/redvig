# Third-party licenses

One file per third-party component: `<id>.cdx.json`, a CycloneDX 1.6 JSON BOM that describes the
component in `metadata.component` and carries the full license text. The format and the rules are in
[specs/distribution/licenses.md](../specs/distribution/licenses.md). `tools/licenses/notices.py`
generates `THIRD-PARTY-NOTICES.txt` from these files.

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
| [aho-corasick.cdx.json](aho-corasick.cdx.json) | aho-corasick 1.1.5 (Fast multiple substring searching.) | Unlicense OR MIT | `bundled` |
| [bstr.cdx.json](bstr.cdx.json) | bstr 1.14.0 (A string type that is not required to be valid UTF-8.) | MIT OR Apache-2.0 | `bundled` |
| [core_detect.cdx.json](core_detect.cdx.json) | core_detect 1.0.0 (A `no_std` version of the `std::is_x86_feature_detected!` macro.) | MIT OR Apache-2.0 | `bundled` |
| [crossbeam-deque.cdx.json](crossbeam-deque.cdx.json) | crossbeam-deque 0.8.8 (Concurrent work-stealing deque) | MIT OR Apache-2.0 | `bundled` |
| [crossbeam-epoch.cdx.json](crossbeam-epoch.cdx.json) | crossbeam-epoch 0.9.21 (Epoch-based garbage collection) | MIT OR Apache-2.0 | `bundled` |
| [crossbeam-utils.cdx.json](crossbeam-utils.cdx.json) | crossbeam-utils 0.8.23 (Utilities for concurrent programming) | MIT OR Apache-2.0 | `bundled` |
| [either.cdx.json](either.cdx.json) | either 1.19.0 (The enum `Either` with variants `Left` and `Right` is a general purpose sum type with…) | MIT OR Apache-2.0 | `bundled` |
| [encoding_rs.cdx.json](encoding_rs.cdx.json) | encoding_rs 0.8.44 (A Gecko-oriented implementation of the Encoding Standard) | (Apache-2.0 OR MIT) AND BSD-3-Clause | `bundled` |
| [encoding_rs_io.cdx.json](encoding_rs_io.cdx.json) | encoding_rs_io 0.1.8 (Streaming transcoding for encoding_rs) | MIT OR Apache-2.0 | `bundled` |
| [globset.cdx.json](globset.cdx.json) | globset 0.4.22 (Cross platform single glob and glob set matching. Glob set matching is the process of…) | Unlicense OR MIT | `bundled` |
| [grep-matcher.cdx.json](grep-matcher.cdx.json) | grep-matcher 0.1.10 (A trait for regular expressions, with a focus on line oriented search.) | Unlicense OR MIT | `bundled` |
| [grep-printer.cdx.json](grep-printer.cdx.json) | grep-printer 0.3.2 (An implementation of the grep crate's Sink trait that provides standard printing of…) | Unlicense OR MIT | `bundled` |
| [grep-regex.cdx.json](grep-regex.cdx.json) | grep-regex 0.1.15 (Use Rust's regex library with the 'grep' crate.) | Unlicense OR MIT | `bundled` |
| [grep-searcher.cdx.json](grep-searcher.cdx.json) | grep-searcher 0.1.18 (Fast line oriented regex searching as a library.) | Unlicense OR MIT | `bundled` |
| [ignore.cdx.json](ignore.cdx.json) | ignore 0.4.35 (A fast library for efficiently matching ignore files such as `.gitignore` against file…) | Unlicense OR MIT | `bundled` |
| [lexopt.cdx.json](lexopt.cdx.json) | lexopt 0.3.2 (Minimalist pedantic command line parser) | MIT | `bundled` |
| [log.cdx.json](log.cdx.json) | log 0.4.35 (A lightweight logging facade for Rust) | MIT OR Apache-2.0 | `bundled` |
| [memmap2.cdx.json](memmap2.cdx.json) | memmap2 0.9.12 (Cross-platform Rust API for memory-mapped file IO) | MIT OR Apache-2.0 | `bundled` |
| [multiversion_no_op.cdx.json](multiversion_no_op.cdx.json) | multiversion_no_op 1.0.0 (Provides a pass-through function attribute called multiversion for optimizing build times) | Apache-2.0 OR MIT | `build-tool` |
| [rayon-core.cdx.json](rayon-core.cdx.json) | rayon-core 1.13.0 (Core APIs for Rayon) | MIT OR Apache-2.0 | `bundled` |
| [rayon.cdx.json](rayon.cdx.json) | rayon 1.12.0 (Simple work-stealing parallelism for Rust) | MIT OR Apache-2.0 | `bundled` |
| [regex-automata.cdx.json](regex-automata.cdx.json) | regex-automata 0.4.19 (Automata construction and matching using regular expressions.) | MIT OR Apache-2.0 | `bundled` |
| [regex-syntax.cdx.json](regex-syntax.cdx.json) | regex-syntax 0.8.12 (A regular expression parser.) | MIT OR Apache-2.0 | `bundled` |
| [rustversion.cdx.json](rustversion.cdx.json) | rustversion 1.0.23 (Conditional compilation according to rustc compiler version) | MIT OR Apache-2.0 | `build-tool` |
| [same-file.cdx.json](same-file.cdx.json) | same-file 1.0.6 (A simple crate for determining whether two file paths point to the same file.) | Unlicense OR MIT | `bundled` |
| [scopeguard.cdx.json](scopeguard.cdx.json) | scopeguard 1.2.0 (A RAII scope guard that will run a given closure when it goes out of scope, even if the…) | MIT OR Apache-2.0 | `bundled` |
| [simdutf8.cdx.json](simdutf8.cdx.json) | simdutf8 0.1.5 (SIMD-accelerated UTF-8 validation.) | MIT OR Apache-2.0 | `bundled` |
| [termcolor.cdx.json](termcolor.cdx.json) | termcolor 1.4.1 (A simple cross platform library for writing colored text to a terminal.) | Unlicense OR MIT | `bundled` |
| [walkdir.cdx.json](walkdir.cdx.json) | walkdir 2.5.1 (Recursively walk a directory.) | Unlicense OR MIT | `bundled` |
| [winapi-util.cdx.json](winapi-util.cdx.json) | winapi-util 0.1.11 (A dumping ground for high level safe wrappers over windows-sys.) | Unlicense OR MIT | `bundled` |
| [windows-link.cdx.json](windows-link.cdx.json) | windows-link 0.2.1 (Linking for Windows) | MIT OR Apache-2.0 | `bundled` |
| [windows-sys.cdx.json](windows-sys.cdx.json) | windows-sys 0.61.2 (Rust for Windows) | MIT OR Apache-2.0 | `bundled` |
| [rust.cdx.json](rust.cdx.json) | Rust 1.99.1 (pinned via rules_rust 0.75.0), the toolchain that builds the redvig CLI | MIT OR Apache-2.0 | `bundled`, `build-tool` |
| [rules_rust.cdx.json](rules_rust.cdx.json) | rules_rust 0.75.0 (Bazel rules for Rust) | Apache-2.0 | `build-tool` |
| [runfiles.cdx.json](runfiles.cdx.json) | runfiles 0.3.0 (runfiles lookup for Rust tests), the CLI integration test's binary resolution | Apache-2.0 | `build-tool` |
| [shimmer.cdx.json](shimmer.cdx.json) | [shimmer](https://huggingface.co/minishlab/shimmer), the word weights of `redvig search`, embedded in the core in another form | MIT | `bundled` |
| [semble.cdx.json](semble.cdx.json) | [semble](https://github.com/MinishLab/semble) 0.9.2, whose rules for the order of results are adapted for `redvig search` | MIT | `derived-source` |
| [mcp-steroid.cdx.json](mcp-steroid.cdx.json) | [JetBrains/mcp-steroid](https://github.com/JetBrains/mcp-steroid) v0.102, our previous version (the Kotlin/MCP core: launcher, PATH and guard logic adapted from `BinLauncher.kt`) | Apache-2.0 | `derived-source` |
| [hermetic_cc_toolchain.cdx.json](hermetic_cc_toolchain.cdx.json) | hermetic_cc_toolchain 4.3.0 (Bazel C toolchain on Zig), the link of the macOS binary on Linux | MIT | `build-tool` |
| [zig.cdx.json](zig.cdx.json) | Zig 0.15.2 (only its C compiler and linker), the link of the macOS binary on Linux | MIT | `build-tool` |
| [toolchains_musl.cdx.json](toolchains_musl.cdx.json) | toolchains_musl 0.2.0 (Bazel rules for static musl toolchains), the Linux static-binary build | Apache-2.0 | `build-tool` |
| [musl.cdx.json](musl.cdx.json) | musl 1.2.3 (the libc statically linked into the Linux redvig binary) | MIT | `bundled` |
| [llvm.cdx.json](llvm.cdx.json) | LLVM 23.1.1 (compiler-rt builtins and libunwind, bundled by the pinned Rust toolchain) | Apache-2.0 with LLVM exception | `bundled`, `build-tool` |
| [ripgrep.cdx.json](ripgrep.cdx.json) | ripgrep 16.0.0 (the pinned release binary that the search tests compare with) | Unlicense OR MIT | `build-tool` |
| [rules_shell.cdx.json](rules_shell.cdx.json) | rules_shell 0.10.0 (Bazel rules for POSIX sh scripts: `sh_test` etc.), the shell tests | Apache-2.0 | `build-tool` |
| [bazelisk.cdx.json](bazelisk.cdx.json) | Bazelisk 1.31.0 (the Bazel launcher downloaded by `bazelw`) | Apache-2.0 | `build-tool` |
| [bazel.cdx.json](bazel.cdx.json) | Bazel 9.3.3 (the pinned build system in `.bazelversion`) | Apache-2.0 | `build-tool` |
| [hugo.cdx.json](hugo.cdx.json) | Hugo 0.169.0 (the pinned release binary that builds redvig.dev) | Apache-2.0 | `build-tool` |
| [setup-bazel.cdx.json](setup-bazel.cdx.json) | setup-bazel 0.19.2 (bazel-contrib/setup-bazel, the CI/Pages cache action) | Apache-2.0 | `build-tool` |
| [rules_java.cdx.json](rules_java.cdx.json) | rules_java 9.9.0 (Bazel rules for Java, under the Kotlin rules) | Apache-2.0 | `build-tool` |
| [rules_kotlin.cdx.json](rules_kotlin.cdx.json) | rules_kotlin 2.4.21 (Bazel rules for Kotlin: the IDE plugin and its tests) | Apache-2.0 | `build-tool` |
| [rules_jvm_external.cdx.json](rules_jvm_external.cdx.json) | rules_jvm_external 7.2 (Bazel rules that fetch the locked Maven jars) | Apache-2.0 | `build-tool` |
| [kotlin.cdx.json](kotlin.cdx.json) | kotlin 2.4.21 (The Kotlin compiler that builds the IDE plugin. Users' code is compiled by the compiler of their IDE) | Apache-2.0 | `build-tool` |
| [intellij-platform.cdx.json](intellij-platform.cdx.json) | intellij-platform 261.27258.169 (The IntelliJ Platform modules, and the libraries that they need, that the IDE plugin is compiled against. Never packaged: the IDE provides them) | Apache-2.0 | `build-tool` |
| [intellij-idea.cdx.json](intellij-idea.cdx.json) | IntelliJ IDEA 2026.3.2 and 2026.1 (the IDEs that CI tests the IDE plugin in, `intellij/smoke/ides.txt`) | JetBrains User Agreement 2.0 | `build-tool` |
| [junit.cdx.json](junit.cdx.json) | junit 4.13.2 (The test framework of the IDE plugin's tests) | EPL-1.0 | `build-tool` |
| [hamcrest-core.cdx.json](hamcrest-core.cdx.json) | hamcrest-core 1.3 (Matchers, used by JUnit 4) | BSD-3-Clause | `build-tool` |
| [zulu-jdk.cdx.json](zulu-jdk.cdx.json) | zulu-jdk 21.52.15+21.0.12 (The Azul Zulu build of OpenJDK 21 that runs the Kotlin compiler and the IDE plugin's tests) | GPL-2.0-only WITH Classpath-exception-2.0 | `build-tool` |
| [cc.cdx.json](cc.cdx.json) | cc 1.15.0 (runs the C compiler in a cargo build; Bazel compiles the C code itself) | MIT OR Apache-2.0 | `build-tool` |
| [find-msvc-tools.cdx.json](find-msvc-tools.cdx.json) | find-msvc-tools 0.1.18 (finds the MSVC compiler, used by cc) | MIT OR Apache-2.0 | `build-tool` |
| [regex.cdx.json](regex.cdx.json) | regex 1.13.2 (An implementation of regular expressions for Rust, used by tree-sitter) | MIT OR Apache-2.0 | `bundled` |
| [shlex.cdx.json](shlex.cdx.json) | shlex 2.0.1 (Split a string into shell words, used by cc) | MIT OR Apache-2.0 | `build-tool` |
| [streaming-iterator.cdx.json](streaming-iterator.cdx.json) | streaming-iterator 0.1.9 (Streaming iterators, used by tree-sitter) | MIT OR Apache-2.0 | `bundled` |
| [tree-sitter.cdx.json](tree-sitter.cdx.json) | tree-sitter 0.27.3 (the parser of the symbol index, in C, with its Rust bindings) | MIT AND Unicode-DFS-2016 | `bundled` |
| [tree-sitter-c.cdx.json](tree-sitter-c.cdx.json) | tree-sitter-c 0.24.2 (C grammar for tree-sitter) | MIT | `bundled` |
| [tree-sitter-go.cdx.json](tree-sitter-go.cdx.json) | tree-sitter-go 0.25.0 (Go grammar for tree-sitter) | MIT | `bundled` |
| [tree-sitter-java.cdx.json](tree-sitter-java.cdx.json) | tree-sitter-java 0.23.5 (Java grammar for tree-sitter) | MIT | `bundled` |
| [tree-sitter-javascript.cdx.json](tree-sitter-javascript.cdx.json) | tree-sitter-javascript 0.25.0 (JavaScript grammar for tree-sitter) | MIT | `bundled` |
| [tree-sitter-language.cdx.json](tree-sitter-language.cdx.json) | tree-sitter-language 0.1.9 (connects a grammar to the library) | MIT | `bundled` |
| [tree-sitter-python.cdx.json](tree-sitter-python.cdx.json) | tree-sitter-python 0.25.0 (Python grammar for tree-sitter) | MIT | `bundled` |
| [tree-sitter-rust.cdx.json](tree-sitter-rust.cdx.json) | tree-sitter-rust 0.24.2 (Rust grammar for tree-sitter) | MIT | `bundled` |
| [tree-sitter-typescript.cdx.json](tree-sitter-typescript.cdx.json) | tree-sitter-typescript 0.23.2 (TypeScript and TSX grammars for tree-sitter) | MIT | `bundled` |
| [tree-sitter-cpp.cdx.json](tree-sitter-cpp.cdx.json) | tree-sitter-cpp 0.23.4 (C++ grammar for tree-sitter) | MIT | `bundled` |
| [tree-sitter-kt.cdx.json](tree-sitter-kt.cdx.json) | tree-sitter-kt 0.1.0 (Kotlin grammar for tree-sitter) | MIT | `bundled` |
| [checkout.cdx.json](checkout.cdx.json) | checkout 7.0.1 (actions/checkout, checks out this repository in every workflow) | MIT | `build-tool` |
| [upload-artifact.cdx.json](upload-artifact.cdx.json) | upload-artifact 7.0.2 (actions/upload-artifact, hands files from one job to the next) | MIT | `build-tool` |
| [download-artifact.cdx.json](download-artifact.cdx.json) | download-artifact 7.0.0 (actions/download-artifact, takes the files that another job uploaded) | MIT | `build-tool` |
| [configure-pages.cdx.json](configure-pages.cdx.json) | configure-pages 6.0.0 (actions/configure-pages, prepares the deployment of redvig.dev) | MIT | `build-tool` |
| [upload-pages-artifact.cdx.json](upload-pages-artifact.cdx.json) | upload-pages-artifact 5.0.1 (actions/upload-pages-artifact, uploads the built site) | MIT | `build-tool` |
| [deploy-pages.cdx.json](deploy-pages.cdx.json) | deploy-pages 5.0.1 (actions/deploy-pages, deploys redvig.dev) | MIT | `build-tool` |
| [platforms.cdx.json](platforms.cdx.json) | platforms 1.1.0 (Bazel's names of systems and CPUs) | Apache-2.0 | `build-tool` |
| [cyclonedx-schema.cdx.json](cyclonedx-schema.cdx.json) | CycloneDX specification 1.6.1 (the JSON schema that `//licenses:cdx_test` checks these files with) | Apache-2.0 | `build-tool` |
| [openssh.cdx.json](openssh.cdx.json) | OpenSSH 10.6p2 or later (`ssh-keygen` from Alpine's package, which signs the install scripts in `tools/release/sign.py`) | SSH-OpenSSH | `build-tool` |

`//licenses:cdx_test` checks every file here against the CycloneDX 1.6 schema and for the required content
(name, version, supplier, copyright, purl if present, website link, full license text,
`redvig:license-expression` and `redvig:usage`). `//licenses:inventory_test` checks that what the build uses
has a file here, with the same version. `//website:site_test` checks that every font redvig.dev
serves has its license text beside it and a file here whose SHA-256 matches the served font.
