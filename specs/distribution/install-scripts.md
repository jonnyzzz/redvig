# Install scripts

```sh
curl -fsSL https://redvig.dev/install.sh | sh
```
```powershell
irm https://redvig.dev/install.ps1 | iex
```

These are the same scripts the updater runs ([updates.md](updates.md)). Each one does two things:

1. Download, check, and unpack every module of the current platform ([modules.md](modules.md)).
2. Hand off to the core: `install redvig`, which writes the launcher and registers `PATH`.

Nothing else. The scripts never write `~/.redvig/bin`, never change shell profiles or the user's
environment (except that `install.ps1` adds `~\.redvig\bin` to the current session's `PATH`), never register redvig with an agent or an IDE, never install system packages or use
`sudo`, never prompt, and never ask a server what to install.

## Generation

The generator (`cli/installgen`) has two modes:

- `installgen render` — pure: templates + the render version (`dist/install/release/version.txt`, or `<major>-dev` before the first release; [../cli/rust.md](../cli/rust.md)) + the module table
  (`dist/install/modules.json`) →
  the scripts. It runs in the Bazel `install_scripts` rule (see [../build/bazel.md](../build/bazel.md))
  and is the only thing the build does. It reads no files off disk beyond its declared inputs and
  never reaches the network; Layer 1 tests it.
- `installgen validate` — release-time: given the archives (local files or downloaded URLs) and the
  module table (`dist/install/modules.json`), it checks the archive size against the row's `size`
  field, the SHA-256, that `path` exists in the unpacked archive, and that a third-party module's
  `license` id has a file in `/licenses`. It is a Layer 5 release check — a manual Bazel target tagged
  `manual` + `requires-network`, run only by the release workflow with its own filter. Layer 1 tests it
  against the fixture archives committed under `cli/installgen/testdata/` and the `modules.json`
  manifest in that directory.

`render` reads `install.sh.tmpl` and `install.ps1.tmpl` (in `dist/install/`), the render version
([../cli/rust.md](../cli/rust.md)), and the module table. The templates hold the installer logic. The generator writes the version and
module table as quoted literals, writes the final line endings (LF for `install.sh`, CRLF for
`install.ps1`, independent of the checkout), and derives the script ID from those final bytes
([signing.md](signing.md)). The output of `render` is exactly what is signed and served. Rendering fails if a placeholder is left over, a platform is missing, or the output
contains non-ASCII bytes (PowerShell 5.1 misreads UTF-8 without a BOM). Layer 1 tests `render` with
real scripts from test data.

## `install.sh` (POSIX `sh`)

- Line 2 is the header line from [signing.md](signing.md). All the code is inside `main()`, called on
  the last line, so a download cut off halfway runs nothing.
- `set -eu`. All messages go to stderr.
- Platform from `uname -s` / `uname -m` (`REDVIG_OS` / `REDVIG_CPU` override it, for tests). On Linux,
  the core is a static musl build, so musl and glibc are both fine and neither is rejected; the binary
  runs on either. If the platform is not in the baked table — an unsupported OS/arch, e.g. macOS x64 or
  a 32-bit arch — the script prints one line `ERROR: redvig does not support <os>/<arch>` to stderr and
  exits 1, installing nothing.
- Needs `curl` or `wget`, `sha256sum` or `shasum`, and the extractor for the chosen module formats.
  The POSIX v1 archives use `tar` and gzip support. Report missing tools before downloading.
- For each module:
  1. If the target directory exists, skip the module.
  2. Download into a new `binaries/.tmp.*` directory: `curl -fsSL --retry 3 --connect-timeout 30 --max-time 900`, or
     `wget -q -O <file> <url>` in a shell loop of three attempts (BusyBox `wget` has no `--tries`).
  3. Check the SHA-256, unpack, and check `path`.
  4. Publish with one rename that refuses an existing target. Unpack into
     `"$staging/<target-name>"`, where `$staging` is the `binaries/.tmp.*` directory this run created,
     and run `mv "$staging/<target-name>" "$binaries/"`: the rename
     goes to `binaries/<target-name>` and fails when another installer already published that
     non-empty directory, so the losing copy can never land inside the winner. (Never
     `mv "$staging" "$binaries/<target-name>"`: if the target exists, that nests the staging directory
     inside it.) If the rename fails and the target exists, delete own copy and use theirs: the same
     name means the same archive.
- Hand off with stdin from `/dev/null`, with the module variables and `REDVIG_INSTALL_SCRIPT_ID`
  set only for that child. A non-zero exit fails the script.

## `install.ps1` (PowerShell 5.1 and 7)

- Same steps. Publish a module with `[System.IO.Directory]::Move(<staging>, <target>)`, which throws
  when the target exists; never `Move-Item`, which nests the source inside an existing target. The
  header line is line 1. The code runs inside `& { ... }` with
  `Set-StrictMode -Version Latest` and `$ErrorActionPreference = 'Stop'`. TLS 1.2 is enabled.
- `$ProgressPreference = 'SilentlyContinue'` while it runs (the progress bar makes downloads crawl).
  The old value is restored in `finally`, because `irm | iex` runs in the caller's session.
- CPU from `PROCESSOR_ARCHITEW6432`, then `PROCESSOR_ARCHITECTURE`. (`RuntimeInformation` is missing
  on the .NET that base Windows 10 ships.) `REDVIG_OS` / `REDVIG_CPU` override both, for tests. If the
  platform is not in the baked table, the script prints one line `ERROR: redvig does not support
  <os>/<arch>` to stderr and exits 1, installing nothing.
- Uses `Invoke-WebRequest -UseBasicParsing -TimeoutSec 900`, `Get-FileHash`, and `Expand-Archive`.
- Hands off with `$null | & $start install redvig`, passing the module variables and script ID
  for the child, and checks `$LASTEXITCODE` on the next line. `$ErrorActionPreference` is
  `Continue` for that one call: the core writes its messages to stderr, and Windows PowerShell 5.1
  turns redirected native stderr into error records that `Stop` would make fatal after the launcher
  was already written. The script body runs inside `& { ... }`, where a plain `$LASTEXITCODE = ...`
  would create a local variable that hides the global one PowerShell updates, so: snapshot it
  with `Get-Variable LASTEXITCODE -Scope Global -ErrorAction SilentlyContinue` (in a fresh session it
  does not exist, and reading it directly under strict mode would stop the script), set
  `$global:LASTEXITCODE = -1` right before the call, catch any exception from the call as a failure,
  read `$global:LASTEXITCODE` right after it, and in `finally` restore the old value, or remove the
  variable if it did not exist. A core that fails to start can never leave an earlier `0` behind; success is
  that fresh exit code being `0`. Restore the temporary variables and
  add `~\.redvig\bin` to the current session's `$env:PATH` on success.

Exit code 0 means installed (or already installed). Anything else is a failure with one `ERROR:` line
on stderr.
