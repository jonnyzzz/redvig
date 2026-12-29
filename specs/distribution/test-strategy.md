# Test strategy

Distribution code breaks on machines we do not own, so every rule in these specs has a test. The lanes
follow our previous version and add the update signature. A rule without a test is a gap in this
document.

## Principles

- **Test the property, not the diff.** For example, assert that `$ProgressPreference` is set before the
  first download, not that a given line exists.
- **Real shells, real OSes.** Unit tests check logic. Only real `sh`, `powershell.exe`, macOS, and
  Windows prove behaviour.
- **No real network in default runs.** Fixtures are served locally over HTTPS with a test CA. Tests
  that reach vendors run only at release time.
- **Test keys only.** Use hybrid ML-DSA-44 and Ed25519 keys for test signatures. The binary under
  test takes a test key set through a seam that release builds do not have.
- **A home with a space**, and on Windows also a non-ASCII one: `HOME="/home/tester one"`,
  `USERPROFILE="C:\Users\tester one"` and `C:\Users\Тест`.

## Where each lane runs

| Lane | Where | Measured by |
|---|---|---|
| Layer 1: Rust unit tests (generator, CLI, signature, updater, binary contract, licenses) | `./bazelw test //...` and CI, on all five targets | `//cli/...` and `//licenses:*_test` |
| Layer 1b: script lint (`sh -n`) | `./bazelw test //...` and CI, on all five targets | `//dist/install:*_test` |
| Layer 1b: script lint (shellcheck, PSScriptAnalyzer, the PowerShell parser) | CI only; shellcheck on Linux, PSScriptAnalyzer and the parser check on Windows | `//dist/install:*_test`, tagged `requires-shellcheck` / `requires-pwsh` |
| Layer 2: Docker lanes (Linux install) | CI only, Linux runners (needs a Docker daemon; each runner runs its native-arch lanes — no QEMU) | `//dist/install:*_test` tagged `requires-docker` |
| Layer 3: native macOS | CI on macos-15, and any Mac with `--config=ci-macos` | `//dist/install:macos_native`, tagged `requires-macos` |
| Layer 4: native Windows | CI only (windows-2025, windows-11-arm) | `windows`-compatible test targets |
| Layer 5: release checks | CI only, release workflow | manual Bazel targets tagged `manual` + `requires-network` |

`./bazelw test //...` runs Layer 1 plus the `sh -n` part of Layer 1b on every machine, hermetic and
cacheable. Shellcheck, PSScriptAnalyzer, and the parser check run in CI where the tools are present;
the CI configs opt into the tagged lanes supported by their runners. The native macOS and Windows
lanes also carry `target_compatible_with`, so no config runs them on another OS.

## Test seams

| Seam | Used by |
|---|---|
| `render(templates, version, modules) -> scripts`, pure | generator and all script lanes |
| A fake core (script lanes): on POSIX platforms a tiny executable `sh` script, `//cli/testing:fake_core_sh`; on Windows a test-only Rust binary, `//cli/testing:fake_core`. Same name as the real binary (`redvig` / `redvig.exe`); it prints its arguments and environment and exits with the code in `REDVIG_FAKE_CORE_EXIT` | script lanes |
| Updater with injectable HTTP, clock, random jitter, process spawner, lock, home, and key set | updater unit tests |
| The updater fixture build `//cli/redvig:redvig_update_fixture` | update end to end, layers 2, 3, and 4 |
| `REDVIG_OS` / `REDVIG_CPU` | script lanes for other platforms |
| A fixture installer that starts a child and a grandchild and then hangs | native timeout tests |

## Layer 1: unit tests (every push, all OSes, seconds)

**CLI surface** ([../cli/README.md](../cli/README.md)):
- `--version` prints the effective version with the CI suffix on CI builds and exits 0. The
  development build setting disables updates regardless of the version label.
- `--help` prints usage on stdout, exits 0. Unknown command prints usage on stderr, exits 2. Bad
  arguments exit 2 with the right message on stderr. `redvig install <x>` for any `x` other than
  `redvig`, `claude`, and `codex` prints `ERROR: unknown install target: <x>` plus the usage text on stderr and exits 2;
  `redvig install` with no argument is a missing-argument usage error (usage on stderr, exit 2).
- `redvig mcp` negotiates `initialize`, handles `notifications/initialized` silently, answers
  `tools/list` (empty) and `ping`, and returns `-32601` for unknown requests with an ID.
  It writes only MCP frames to stdout and exits 0 on clean stdin EOF.
- `install redvig` never reads stdin and never prompts; its stderr output names the launcher path and the MCP server command line (`<launcher> mcp`), and nothing else. Warnings and notices (the PATH warning, the new-terminal notice, one malformed-ID warning) are allowed on stderr and are not "next steps" text; with a malformed `REDVIG_INSTALL_SCRIPT_ID` the install still succeeds.

**Generator and module table** ([modules.md](modules.md), [install-scripts.md](install-scripts.md)):
`render` is pure — every platform present; `redvig` required; bad `id`, non-HTTPS or `latest` URL,
wrong archive format for the target platform, absolute or `..` `path`, an absent or non-integer
`size`, and a third-party module without a `license` id are all rejected. The output has no leftover
placeholders and contains only ASCII. Values with `'`, spaces, or `$` still produce working scripts.
The script IDs match the final rendered bytes using the procedure in [signing.md](signing.md).
Changing `--//cli:version_suffix` or `--//cli:release` leaves the rendered bytes unchanged.
`install.sh` is LF-only and `install.ps1` is CRLF-only, also when the templates are checked out with
the other line endings. `//website:site_test` checks that the served scripts are byte-identical to the
`render` outputs, that their embedded script IDs recompute, and, once signing lands, that each
committed signature verifies the served bytes. `//dist/install:release_match_test` requires both
signatures once a release is recorded, verifies them with the core's built-in keys, and checks that a
signature of the other script is rejected; before the first release it accepts only an unsigned tree.
`validate`, run against the
fixture archives committed under `cli/installgen/testdata/` and the `modules.json` manifest in that
directory, rejects a wrong size, a wrong SHA-256, a `path` missing from the archive, and a license id
with no file in `/licenses`.

**Script text:** `install.sh` ends with `main "$@"` and has only definitions before it; `$ProgressPreference`
is set before the first download and restored in `finally`; no `RuntimeInformation` lookup outside `try`;
`$LASTEXITCODE` is read right after the handoff; no agent registration, no write to `bin/`, no `sudo`, no
profile edit; `sh -n` accepts the rendered `install.sh` (the PowerShell parser check on `install.ps1`
lives in Layer 1b, where pwsh is present).

**Signature** ([signing.md](signing.md)): accept a valid hybrid signature from either built-in key
and a committed fixture signed with OpenSSH 10.6p2 or later. Reject tampering with the script or either
signature component, Ed25519 alone, unknown keys or algorithms, wrong namespace or hash, invalid
SSHSIG framing, a signature over 16 KiB, and a script over 1 MiB. Verify the signature before reading
the header. Then reject a missing header, wrong filename, and a mismatched script ID. Verification
runs in the binary with compiled-in keys.

**Updater** ([updates.md](updates.md)):
- the first check falls in 1–60 s and later ones in 3–8 h;
- `.sig` is requested before the script, both with a cache-busting query and a 30 s timeout;
- each off switch (the file, each variable value, dev build) makes no network call, including one
  created between the two requests;
- the restart check comes first: the active launcher's ID differs from the session's start-up ID →
  restart notice once, also when the verified ID then equals the launcher's and nothing installs;
- same script ID as the active launcher → no install;
- a different validly signed ID triggers install even when the release label is unchanged, and an
  older signed script is installed too (accepted rollback, [signing.md](signing.md));
- no installed ID → skip;
- the session ID is taken only when the launcher points at the running executable; a launcher
  replaced between dispatch and startup gives no session ID and a restart notice at the first check;
- a failed download still sends a pending restart notice;
- the update lock: a second session that finds it held makes no install; the launcher ID is re-read
  under the lock; on POSIX, after `redvig mcp` is killed mid-install, a second updater cannot take
  the lock until the supervisor has ended the installer, and with a hanging installer it can take
  it right after the (test-shortened) deadline; on Windows, killing `redvig mcp` ends
  the installer's Job Object and frees the lock;
- after the installer exits, a launcher with the candidate ID or with a third ID reports the
  restart, and an unchanged launcher logs a failure;
- a bad signature never spawns;
- the installer runs in `~/.redvig/update/` with the allowlisted environment: a decoy `curl` or
  `tar` first on the inherited `PATH` and in the session's working directory never runs, an
  inherited `TAR_OPTIONS`, `PSModulePath`, or `SystemRoot` does not reach it, and `REDVIG_UPDATE=1`
  skips the `PATH` registration;
- a failure retries at the next check; logs over 30 days old are deleted;
- the restart notice appears once per process on stderr and once as an MCP `notifications/message`;
  after `logging/setLevel` above `notice`, it appears on stderr only;
- startup with no launcher or no valid ID: no check, no notice; the ID removed while a check is in
  flight: no install;
- while checks fail, the session keeps answering MCP requests without delay;
- nothing but MCP frames appears on stdout, on every path.

**Binary contract** ([binary-contract.md](binary-contract.md)):
- `install redvig` fails before writing anything when a module path is missing;
- an unlisted `REDVIG_MODULE_X` is ignored, and the binary never lists `binaries/`;
- it is idempotent;
- a successful rewrite records the installer ID in the new launcher's comment line and never as an
  exported variable; the launcher clears an inherited `REDVIG_INSTALL_SCRIPT_ID`. An ID that is not
  exactly 64 lowercase hex characters is treated as absent. A direct install with no ID keeps the
  existing ID when the launcher points at the same core binary, and writes none otherwise. A failed rename keeps the old launcher and its ID;
- the POSIX launcher is mode `0755` and the Windows launcher is pure ASCII with CRLF;
- a `PATH` problem only warns.

**Profile choice** (with a fake home): zsh with and without `ZDOTDIR`; bash with each of
`.bash_profile` / `.bash_login` / `.profile` present, and with none; fish (no file changed). The block is
added once, and the rest of the file is kept byte for byte. An existing symlink that does not point into
`~/.redvig`, or a regular file named `redvig` in a `PATH` directory, is left alone.

**Licenses** ([licenses.md](licenses.md)): every file passes the CycloneDX 1.6 schema and has the
required fields and full texts, and the files match what the build uses; a module `license` id with no file fails; `THIRD-PARTY-NOTICES.txt` is
generated from the right files and is present in the core archive.

## Layer 1b: script lint (`sh -n` everywhere, the rest in CI)

Modelled on the `installer-gen` integration tests of [JetBrains/mcp-steroid](https://github.com/JetBrains/mcp-steroid). The CycloneDX check stays in Layer 1
(licenses); it is not repeated here.

- `sh -n` on the rendered `install.sh`, on every OS (a `sh_test`; on Windows it runs through the
  Bash of Git for Windows, a host prerequisite listed in [bazel.md](../build/bazel.md)).
- shellcheck on the rendered `install.sh` — Linux CI runners only (the scripts are identical everywhere),
  tagged `requires-shellcheck`, `target_compatible_with = ["@platforms//os:linux"]`.
- PSScriptAnalyzer and the PowerShell parser check on the rendered `install.ps1` — Windows CI runners,
  tagged `requires-pwsh`, `target_compatible_with = ["@platforms//os:windows"]`. The parser check is
  what makes the whole file load; the `Invoke-MyCommands`-style checks in the templates stay, as tests.
- Both host-tool checks are `sh_test`s that invoke the host `shellcheck` / `pwsh` (or `powershell.exe`)
  with `local = True` and `env_inherit = ["PATH"]`, so the tool is found under `--incompatible_strict_action_env`.
  Bazel 9 has no built-in PowerShell rule, so no new toolchain is needed.

## Layer 2: script lanes in containers (CI: Linux x64 and arm64, minutes)

An HTTPS side-car serves the fixture archives. The fake core stands in for redvig (POSIX `sh` script,
`//cli/testing:fake_core_sh`). Docker images are pinned by digest (the ubuntu/debian/fedora/alpine base,
by digest), and each lane is a `bazel test` target tagged `requires-docker` with
`target_compatible_with = ["@platforms//os:linux"]`; they run only in CI, on the Linux runners. Each
runner runs its native-arch lanes — `ubuntu-24.04` x64, `ubuntu-24.04-arm` arm64 — with no QEMU
emulation. The test images carry the test CA: the fixture images are built on the pinned base images
and add the CA to the system trust store, so the installer's own `curl`/`wget` trust the side-car
without any flag; the CA is never shipped outside the tests.
Files reach containers through `docker cp` or a `docker build` context. The Linux lanes use
`/var/run/docker.sock` by default and run without bind mounts or access to the user's `HOME`.

- **ubuntu, dash:** a release with the core module. A fresh install downloads the archive once, the
  directory name is right, the handoff gets the module variables with stdin at EOF, and stdout stays
  empty. A second run downloads nothing.
- **debian, fedora, alpine:** the same install, including the musl-based image on alpine (the official
  alpine arm64 image runs the arm64 lane) where the static musl core must run (this proves musl is
  accepted, not refused).
- **Failure cases** (each distro):
  - `wget` only (on alpine, BusyBox `wget` with `curl` absent);
  - `tar` missing: fails before any download. Installation succeeds without `unzip`
    (`//dist/install:failure_test`, on the Linux and macOS hosts, not in a container);
  - a tampered archive, a corrupt archive, and an archive missing `path`: no directory created;
  - a script cut off halfway runs nothing;
  - two installers at once, held at the publish step so both find the target missing: one
    directory with the archive's contents and no `.tmp.*` inside it, both exit 0;
  - a fake core that fails: the script fails and the launcher is unchanged;
  - an unsupported platform (`REDVIG_OS` / `REDVIG_CPU` set to an OS/arch that is not in the baked
    table, e.g. `linux`/`i386`): the script prints `ERROR: redvig does not support <os>/<arch>`, exits 1,
    and installs nothing;
  - `.tmp.*` older than 24 h is removed, and newer ones are kept.
- **Update end to end, with the updater fixture build** `//cli/redvig:redvig_update_fixture`
  (`testonly`, not the release artifact): the release updater code compiled with the Cargo feature
  `update-fixture`, which reads the base URL, a CA bundle, the trusted keys, and shortened timings
  from `REDVIG_TEST_UPDATE_*` variables and treats the build as update-eligible. No shipped target
  enables the feature; a Layer 1 test checks that the release binary contains none of those variable
  names. The same build reads the server of `redvig ide download` from `REDVIG_TEST_IDE_*`
  (`//cli:ide_download_end_to_end`, which makes the same check), and the server of the usage event from
  `REDVIG_TEST_TELEMETRY_*` (`//cli:telemetry_end_to_end`, [telemetry.md](../cli/telemetry.md)). Two trust paths: the updater trusts the signed-script endpoint only through
  `REDVIG_TEST_UPDATE_CA`; the installer it starts downloads archives with the lane's system trust,
  which carries the fixture CA (the Layer 2 image; on macOS `CURL_CA_BUNDLE`, which the fixture
  build sets in the installer's environment and which needs no keychain or privileges; `LocalMachine\Root` on the Windows CI runner). The
  test:
  install A; serve a signed B; start `redvig mcp`: B is installed, the launcher points at B, and the
  restart notice appears. Serve B again and it is skipped. Serve a script signed by an unknown
  key and it is rejected. A validly signed script with different bytes is eligible even if its
  version label is unchanged.
- **Timeout:** the fixture installer starts a child, which starts a grandchild, and the child exits
  so the grandchild is orphaned; the installer hangs. After the (test-shortened) timeout the installer
  and the grandchild are gone before the lock is released, and the next check retries.

## Layer 3: native macOS (`macos-15`, arm64 runner, CI)

- Run the rendered `install.sh` with the real core, from `bash`, `zsh`, and `sh`, in a fresh `HOME`.
- **PATH:** `~/.redvig/bin` already on `PATH`; a writable `~/.local/bin` on `PATH` (symlink made); and
  neither, with `SHELL=/bin/zsh` and with `SHELL=/bin/bash`. In the last case, a new login shell
  (`zsh -l -c` / `bash -l -c 'command -v redvig'`) finds the launcher.
- The launcher runs the bundled core binary; it always sets `REDVIG_MODULES` and
  `REDVIG_MODULE_REDVIG`, overriding any inherited values, and it does not change the caller's
  environment in any other way.
- Update end to end and the timeout test, as in layer 2, with the updater fixture build.

## Layer 4: native Windows (`windows-2025` and `windows-11-arm`, CI)

Run everything under both `powershell.exe` 5.1 and `pwsh` 7, with a spaced profile and a non-ASCII
profile. The fake core is the test-only Rust binary `//cli/testing:fake_core` — named `redvig.exe`,
printing its arguments and environment, exiting with the code in `REDVIG_FAKE_CORE_EXIT`. (A batch
file named `redvig.exe` cannot be executed by the install script or the launcher, so the fixture cannot
be a script.) The update tests run the updater fixture build, not the release artifact.

- `irm <local https>/install.ps1 | iex` with the real core: the install succeeds; the output never
  contains `The property 'OSArchitecture' cannot be found`; the caller's `$ProgressPreference` and
  environment are as before, apart from the session `PATH`.
- The launcher runs the bundled core binary; it always sets `REDVIG_MODULES` and
  `REDVIG_MODULE_REDVIG`, overriding any inherited values, and it does not change the caller's
  environment in any other way.
- A fake core that exits 42 makes the script fail.
- Failure cases: a tampered archive, a corrupt archive, and an archive missing `path` leave no
  directory; two installers at once both succeed; an unsupported platform (`REDVIG_OS` / `REDVIG_CPU`
  set to an OS/arch not in the baked table) prints `ERROR: redvig does not support <os>/<arch>`, exits 1,
  and installs nothing.
- **PATH:** the test saves the user `Path` and restores it afterwards. It runs three times: with `Path`
  missing, as `REG_SZ`, and as `REG_EXPAND_SZ` containing `%USERPROFILE%` and an entry longer than 1024
  characters. Afterwards the entry appears once, the type and every other entry are unchanged, and
  `%USERPROFILE%` is still unexpanded. The `REG_SZ` case gets the absolute path. In each case a process
  started with the environment built from the refreshed registry finds `redvig`. A second install adds
  nothing.
- **Broadcast:** a small test window started before the install receives `WM_SETTINGCHANGE` with
  `"Environment"`.
- **`redvig.cmd`:** run as `C:\Windows\System32\cmd.exe /d /e:on /v:off /s /c ""%USERPROFILE%\.redvig\bin\redvig.cmd" <args>"` (the path `install redvig` printed; a decoy `cmd.exe` in the working directory never runs) (with a spaced profile and an
  argument containing a space) from Node `child_process.spawn`, from a Rust `std::process::Command` test,
  and, as the launcher itself, from an interactive `cmd.exe` and from `cmd.exe /e:off` (extensions
  off); with the supported argument characters, and with a profile path containing a literal
  `%NAME%` pair; the core receives the same
  arguments and the exit code passes through (0, 1, and 42). Every launcher written is 1024 bytes
  with line 2 at byte 256. The caller's environment is unchanged afterwards. The
  launcher is replaced, by one whose core path and version are longer and then by one whose are
  shorter, and between launchers with and without an installer ID, in both directions, while another
  `cmd.exe` is inside the core, which then exits 42: that `cmd.exe` runs
  nothing else afterwards and exits 42.
- Under `powershell.exe` 5.1 with stderr redirected to a file, a core that writes to stderr and
  exits 0 gives a successful install; one that exits 1 fails it.
- After a native command that exited 0, a core that cannot start (a corrupt `redvig.exe`) fails the
  install, and a core that exits 0 passes it, under both `powershell.exe` 5.1 and `pwsh` 7; the
  caller's `$LASTEXITCODE` is restored afterwards. The same in a fresh `-NoProfile` session that
  has never run a native command: the install works and leaves no `$LASTEXITCODE` behind.
- Update end to end through `powershell.exe -File` on the downloaded `.ps1` in `~/.redvig/update/`,
  and the timeout test (child and grandchild killed).

## Layer 5: release checks (every release, real network)

The Layer 5 checks are Bazel targets tagged `manual` + `requires-network` — Bazel's `manual` tag keeps
them out of `//...`, and the release workflow is the only runner (its own filter).

- Resolve the vendor modules and check their vendor signatures (none in v1, but the step exists).
- `installgen validate` over the release archives — local files or downloaded URLs — checking size,
  SHA-256, `path` existence, and the license id. The expected size comes from the row's `size` field in
  `modules.json`.
- Download every module URL in the new scripts and compare hashes.
- `tools/release/check_archives.py`: the files, permissions, and notices of each archive, and the format of each core
  ([../cli/rust.md](../cli/rust.md), § Binary). `//tools:release_test` tests it in Layer 1 with made-up binaries:
  swapped CPUs, symbols without debug information, another library, a missing JAR.
- `tools/release/verify_assets.py`: the published archives equal the record, before the signing. The same test serves it
  missing, truncated, and changed archives, and checks the order of the jobs in `release.yml`.
- From the first signed release on, require both signatures and verify them with
  `redvig verify-script` from the candidate's Linux x64 archive and, once a verifier-equipped release
  has shipped, from the previous release's Linux x64 archive. Before it, no signature is published
  and the archive and script-ID checks still apply.
- Run each packed core on a runner of its own OS and CPU: `--version`, a search, and an MCP session.
- The CI checks before deploy ([release-process.md](release-process.md)).

## Gating

- Layers 1 and 1b must pass on every PR (`./bazelw test //...` locally; the per-runner CI configs in CI).
- Layer 2 must pass on every PR (CI; needs a Docker daemon).
- Layers 3 and 4 run on every PR (CI; `target_compatible_with`, one per runner) and must pass before
  merging any change to the templates, the generator, the module table, the core's binary, the updater,
  or the binary contract. Layer 3 needs only what every Mac has, so it also runs on a developer's Mac
  with `--config=ci-macos`.
- Layer 5 must pass for the exact publication commit before Pages deploys the release.
