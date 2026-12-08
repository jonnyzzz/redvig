# Third-party licenses

One file per third-party component: `<id>.cdx.json`, a CycloneDX 1.6 JSON BOM that describes the
component in `metadata.component` and carries the full license text. The format and the rules are in
[specs/distribution/licenses.md](../specs/distribution/licenses.md). Later, the SBOM and
`THIRD-PARTY-NOTICES.txt` will be generated from these files.

| File | Component | License | Usage |
| --- | --- | --- | --- |
| [inter-tight.cdx.json](inter-tight.cdx.json) | Inter Tight 5.3.1 (Fontsource), the site's sans-serif font | OFL-1.1 | `website` |
| [geist-mono.cdx.json](geist-mono.cdx.json) | Geist Mono 1.9.2, the site's monospace font | OFL-1.1 | `website` |

`//website:site_test` checks that every font redvig.dev serves has its license text beside it and a
file here whose SHA-256 matches the served font.

## Derived-source provenance awaiting verification

redvig uses source adapted from [JetBrains/devrig](https://github.com/JetBrains/devrig), our
previous version, in an independent Git repository. The upstream revision, supplier, license, and
NOTICE still need verification before adding the CycloneDX entry. [#12](https://github.com/jonnyzzz/redvig/issues/12)
