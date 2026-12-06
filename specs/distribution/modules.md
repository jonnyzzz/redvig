# Modules

A release is a set of **modules**. Each module is one archive for one platform, unpacked into its own
directory in `~/.redvig/binaries/`. The **core** module `redvig` (the binary) is required on every
platform. Others are per release — an IDE plugin, a native helper — and the install scripts do not
care what a module is for, so adding one changes release data, not script code.

In v1 there is no third module. The core is a single self-contained binary (a static musl build on
Linux, an ordinary build on macOS and Windows), so the module table has one row per platform and no
runtime module ships.

## Module table

The table lives at `dist/install/modules.json` — the generator's release-time input, baked into the
rendered scripts by the `install_scripts` rule (see [../build/bazel.md](../build/bazel.md)). One
top-level `platforms` map, keyed by platform id (`linux-x64`, `linux-arm64`, `macos-arm64`,
`windows-x64`, `windows-arm64`); each value is an ordered list of rows with exactly the fields below.
The generator validates the rows and the build fails on a bad id, a non-HTTPS or `latest` URL, an
unknown `format`, `zip` outside Windows, an absolute or `..` `path`, a `path` missing from the archive,
or a third-party module without a `license` id.

The release bakes into the scripts a list of modules for each supported platform:

| Field | Meaning |
|---|---|
| `id` | `[a-z][a-z0-9-]*`, unique per platform. `redvig` is the core. |
| `version` | The module's own version. |
| `url` | `https://`, a fixed release URL (never `latest`). |
| `sha256` | SHA-256 of the archive. |
| `format` | `zip` or `tar.gz` (`zip` on Windows). |
| `path` | A relative path inside the unpacked archive. For the core, the binary's relative name (`redvig` / `redvig.exe`). |
| `license` | For third-party modules: the id of its file in `/licenses`. |

When the release is built, the generator downloads every archive, checks its hash, rejects absolute or
`..` paths, and checks that `path` exists. A third-party runtime archive must also pass the vendor's
signature check.

## Handoff to the core

Once all modules of the platform are in place, the script runs the core binary with
`install redvig`. The module paths go only to that one child process, through these variables:

- `REDVIG_MODULE_<ID>`: the absolute `path` of each module (id upper-cased, `-` becomes `_`, for
  example `REDVIG_MODULE_REDVIG`);
- `REDVIG_MODULES`: the release's module ids, separated by spaces. The core ignores any
  `REDVIG_MODULE_*` variable whose id is not in this list.

The core writes the same variables into the launcher ([launcher.md](launcher.md)). The v1 core has no
runtime dependency: it needs no other module at launch, and it runs anywhere the binary runs.

If any module fails to install, the script stops before the handoff, and the launcher stays on the
previous release.
