# Modules

A release is a set of **modules**. Each module is one archive for one platform, unpacked into its own
directory in `~/.redvig/binaries/`. The **core** module `redvig` (the binary) is required on every
platform. Others are per release — an IDE plugin, a native helper — and the install scripts do not
care what a module is for, so adding one changes release data, not script code.

The core is a single self-contained binary (a static musl build on Linux, an ordinary build on macOS and
Windows). The module `intellij` is ours too: the IDE plugin, and the code that redvig sends to it
([plugin.md](../intellij/plugin.md)). It is the same on every platform, as a `.tar.gz` and as a `.zip` for
Windows. Its `path` is the plugin's JAR, `redvig/lib/redvig.jar`; `redvig-runtime.jar` is at the root of the module.
No runtime module ships.

## Module table

The table lives at `dist/install/modules.json` — baked into the rendered scripts by the
`install_scripts` rule (see [../build/bazel.md](../build/bazel.md)). One top-level `platforms` map,
keyed by platform id (`linux-x64`, `linux-arm64`, `macos-arm64`, `windows-x64`, `windows-arm64`); each
value is an ordered list of rows with exactly the fields below. The canonical archive URL for our own modules is
`https://github.com/jonnyzzz/redvig/releases/download/v<version>/redvig-<version>-<os>-<arch>.<format>`
for the core, and `redvig-intellij-<version>.<format>` in the same release for the IDE module
(`.zip` on Windows, `.tar.gz` elsewhere) — an implementer should not guess a different pattern;
third-party vendor modules carry the vendor's own fixed `https://` URL.

The generator has two modes (see [install-scripts.md](install-scripts.md) § Generation):

- `installgen render` — pure: templates + the render version ([../cli/rust.md](../cli/rust.md)) + this table → the scripts. It runs in the Bazel
  `install_scripts` rule. It reads nothing off the network, and nothing off disk beyond the declared
  inputs. It validates the rows and fails the build on a bad id, a non-HTTPS or `latest` URL, an
  unsupported format for the platform (`zip` on Windows, `tar.gz` on POSIX), an absolute or
  `..` `path`, an absent or non-integer
  `size`, or a third-party module without a `license` id. It does **not** check `path` against
  archive bytes — it has none.
- `installgen validate` — release-time: given the archives (local files or downloaded URLs) and the
  module table (`dist/install/modules.json`), checks the archive size against the row's `size`
  field, the SHA-256, that `path` exists in the unpacked archive, and that a third-party module's
  `license` id has a file in `/licenses`. It is a Layer 5 release check — a manual Bazel target
  tagged `manual` + `requires-network`, run only by the release workflow with its own filter. Layer 1
  tests it against the fixture archives committed under `cli/installgen/testdata/` and the
  `modules.json` manifest in that directory.

The release bakes into the scripts a list of modules for each supported platform:

| Field | Meaning |
|---|---|
| `id` | `[a-z][a-z0-9-]*`, unique per platform. `redvig` is the core. |
| `version` | The module's own version. |
| `url` | `https://`, a fixed release URL (never `latest`). |
| `sha256` | SHA-256 of the archive. |
| `size` | The archive's size in bytes, an integer. |
| `format` | `zip` on Windows, `tar.gz` on POSIX. |
| `path` | A relative path inside the unpacked archive. For the core, the binary's relative name (`redvig` / `redvig.exe`). |
| `license` | For third-party modules: the id of its file in `/licenses`. |

Release-time `validate` (and the release workflow) also verify the third-party archives against the
vendor's signature; v1 ships none, but the step exists.

## Handoff to the core

Once all modules of the platform are in place, the script runs the core binary with
`install redvig`. The module paths go only to that one child process, through these variables:

- `REDVIG_MODULE_<ID>`: the absolute `path` of each module (id upper-cased, `-` becomes `_`, for
  example `REDVIG_MODULE_REDVIG`);
- `REDVIG_MODULES`: the release's module ids, separated by spaces. The core ignores any
  `REDVIG_MODULE_*` variable whose id is not in this list.
- `REDVIG_INSTALL_SCRIPT_ID`: the installer's content identity ([signing.md](signing.md)), for this
  handoff only.

The core writes `REDVIG_MODULES` and the `REDVIG_MODULE_<ID>` variables into the launcher. It records
the installer ID only as a comment there and clears any inherited `REDVIG_INSTALL_SCRIPT_ID`
([launcher.md](launcher.md)). The v1 core has no
runtime dependency: it needs no other module at launch, and it runs anywhere the binary runs.

If any module fails to install, the script stops before the handoff, and the launcher stays on the
previous release.
