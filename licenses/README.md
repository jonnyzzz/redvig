# Third-party licenses

One file per third-party component: `<id>.cdx.json`, a CycloneDX 1.6 JSON BOM that describes the
component in `metadata.component` and carries the full license text. The format and the rules are in
[specs/distribution/licenses.md](../specs/distribution/licenses.md). Later, the SBOM and
`THIRD-PARTY-NOTICES.txt` will be generated from these files.

| File | Component | License | Usage |
| --- | --- | --- | --- |
| [inter-tight.cdx.json](inter-tight.cdx.json) | Inter Tight 5.3.1 (Fontsource), the site's sans-serif font | OFL-1.1 | `website` |
| [geist-mono.cdx.json](geist-mono.cdx.json) | Geist Mono 1.9.2, the site's monospace font | OFL-1.1 | `website` |
| [rust.cdx.json](rust.cdx.json) | Rust 1.99.1 (pinned via rules_rust 0.75.0), the toolchain that builds the redvig CLI | MIT OR Apache-2.0 | `bundled`, `build-tool` |
| [rules_rust.cdx.json](rules_rust.cdx.json) | rules_rust 0.75.0 (Bazel rules for Rust) | Apache-2.0 | `build-tool` |
| [devrig.cdx.json](devrig.cdx.json) | devrig 1.0.0-SNAPSHOT (our previous version), the signing/update logic and launcher scripts are adapted from it | Apache-2.0 | `derived-source` |
| [toolchains_musl.cdx.json](toolchains_musl.cdx.json) | toolchains_musl 0.2.0 (Bazel rules for static musl toolchains, gcc 11.3.0 / musl 1.2.3), the Linux static-binary build | Apache-2.0 | `build-tool` |
| [musl.cdx.json](musl.cdx.json) | musl 1.2.3 (the libc statically linked into the Linux redvig binary) | MIT | `bundled` |
| [llvm.cdx.json](llvm.cdx.json) | LLVM 23.1.1 (compiler-rt builtins and libunwind, bundled by the pinned Rust toolchain) | Apache-2.0 with LLVM exception | `bundled`, `build-tool` |

`//website:site_test` checks that every font redvig.dev serves has its license text beside it and a
file here whose SHA-256 matches the served font.
