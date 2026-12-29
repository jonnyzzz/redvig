# What the core binary must do

The install scripts and the website stay small because the **core binary** does the rest. This file
lists everything the binary owes the distribution. Each item is tested ([test-strategy.md](test-strategy.md)).

## 1. Global rules

- **Stdout:** diagnostics never go to stdout. In `redvig mcp`, stdout carries only MCP frames. All
  messages below go to stderr.
- **Stdin:** `install redvig` and the updater never read stdin and never prompt.
- **Home:** always `~/.redvig` (`%USERPROFILE%\.redvig`); the literal appears once in the code.
- **Version:** `redvig --version` prints the effective build version. CI appends the suffix to
  the base major from `cli/VERSION` and supplies the same full version to every release target.
  Development builds disable updates through a build setting.
- **Modules:** the binary reads module paths only from `REDVIG_MODULES` and `REDVIG_MODULE_<ID>`
  ([modules.md](modules.md)). It never scans `binaries/`.
- **Keys:** the two public keys from `distribution/allowed_signers` are compiled in.

## 2. `redvig install redvig`

The install script runs this with the new binary as its last step. It must be idempotent, and it
returns 0 on success and non-zero on failure. In order:

1. **Check** that `REDVIG_MODULES` contains `redvig` and every listed module path exists.
2. **Put `~/.redvig/bin` on `PATH`** (platform rules below), except when `REDVIG_UPDATE=1`: the
   updater sets it, and the first install already did this step. A `PATH` problem is reported as a warning
   and does not fail the command. Agents start the launcher by its absolute path.
3. **Write the launcher** ([launcher.md](launcher.md)) as the last install step. Record the script ID
   from `REDVIG_INSTALL_SCRIPT_ID` in the launcher's `redvig installer id:` line. Accept only exactly
   64 lowercase hex characters; any other value is treated as absent, with one warning on stderr.
   A direct install without a valid ID keeps the existing launcher's ID if that launcher points at
   the same core binary (re-running `install redvig` changes nothing), and otherwise writes no ID,
   which leaves no update baseline until the next scripted install. Write `bin/redvig.new.<random>` (Windows:
   `bin/redvig.cmd.new.<random>`), set it executable, then rename it over the old file in one step.
   If the rename fails, retry a few times, then keep the old launcher and exit non-zero.
4. **Print** the launcher path and the MCP server command line (`<launcher> mcp`). This is the only
   next-steps text. PATH warnings and the new-terminal notice may also go to stderr.

It never registers redvig with an agent and never touches an IDE. Agent registration is a separate
explicit command, `redvig install claude` or `redvig install codex` ([../cli/plugins.md](../cli/plugins.md)). Any other name is not an
install target — it prints `ERROR: unknown install target: <x>` with the usage text on stderr and
exits 2. `redvig install` with no argument is a missing-argument usage error.

### macOS (and Linux)

- Launcher: `~/.redvig/bin/redvig`, POSIX `sh`, mode `0755`.
- `PATH`:
  1. If `~/.redvig/bin` is already on `PATH`, do nothing.
  2. Otherwise, if a directory on `PATH` under `$HOME` is writable (for example `~/.local/bin`),
     create the symlink `<dir>/redvig` → `~/.redvig/bin/redvig`. Replace it only if it is already a
     symlink pointing into `~/.redvig`; if another file named `redvig` is there, leave it and go to step 3.
  3. Otherwise, add this block to the login profile of the user's shell, chosen from `$SHELL`:
     - zsh (the macOS default): `${ZDOTDIR:-$HOME}/.zprofile`;
     - bash: the first that exists of `~/.bash_profile`, `~/.bash_login`, `~/.profile` (bash reads only
       the first one); if none exists, `~/.bash_profile` on macOS and `~/.profile` on Linux;
     - any other shell: change no file, and print the line to add.

     The file is created if needed. The block is written once and is recognised by its marker lines:
     ```sh
     # >>> redvig >>>
     export PATH="$HOME/.redvig/bin:$PATH"
     # <<< redvig <<<
     ```
  4. Print that a new terminal is needed when step 3 changed something (the profile edit). Step 2's
     symlink lives in an already-on-PATH directory, so it needs no new terminal.
- The binary needs no Gatekeeper handling: files downloaded by `curl` carry no quarantine attribute.

### Windows

- Launcher: `%USERPROFILE%\.redvig\bin\redvig.cmd` (CMD, ASCII, CRLF, paths relative to itself,
  see [launcher.md](launcher.md)). No PowerShell at launch.
- `PATH`, in one short PowerShell command run only by `install redvig` (never at launch):
  1. Read the user `Path` from `HKCU\Environment` **unexpanded**
     (`RegistryKey.GetValue('Path', '', 'DoNotExpandEnvironmentNames')`), together with its type. If the
     value is missing, treat it as empty with type `REG_EXPAND_SZ`.
  2. Split the stored value on `;` and drop every segment that resolves to `<profile>\.redvig\bin`.
     Compare case-insensitively, ignoring a trailing `\`; for `REG_EXPAND_SZ`, expand the segment's
     environment references for the comparison only, which matches the raw `%USERPROFILE%\.redvig\bin`;
     for `REG_SZ`, compare the segment as stored. Keep every other segment exactly as stored, empty
     ones included. If the surviving segments, with the canonical
     entry appended, are exactly the original value, stop — the entry is already there. Otherwise
     continue with the surviving segments, appending the canonical entry at the end (step 3).
  3. Append the entry — the raw `%USERPROFILE%\.redvig\bin` for `REG_EXPAND_SZ` (storing the expanded
     path there would break `%USERPROFILE%` being kept unexpanded), the absolute path for `REG_SZ`,
     whose references are never expanded — and write the value back **with its original type**
     (`RegistryKey.SetValue` with that `RegistryValueKind`). Never use `setx`, which cuts values at 1024
     characters.
  4. Broadcast the change so that new terminals see it: call `SendMessageTimeoutW(HWND_BROADCAST,
     WM_SETTINGCHANGE, 0, "Environment", SMTO_ABORTIFHUNG, 5000, ...)` directly. Never set or remove a
     user variable to trigger the broadcast; that would clobber a variable of the same name.
- Whenever the binary writes an agent registration (a separate, explicit command), the Windows command
  is `<system cmd.exe> /d /e:on /v:off /s /c ""%USERPROFILE%\.redvig\bin\redvig.cmd" mcp"`, with the absolute system `cmd.exe` path ([launcher.md](launcher.md)).
- Replacing `redvig.cmd` while `cmd.exe` runs it works: `cmd.exe` opens the file with full sharing,
  and the fixed-size launcher leaves nothing partial for the old `cmd.exe` to read ([launcher.md](launcher.md)).
- The install script also adds the directory to the current PowerShell session ([install-scripts.md](install-scripts.md)).

## 3. Auto-update

In `redvig mcp` only, as specified in [updates.md](updates.md):

- Check the off switches (`~/.redvig/no-update`, `REDVIG_NO_UPDATE`, dev build) before every network
  call.
- Verify the hybrid post-quantum signature natively ([signing.md](signing.md)) before reading
  the script header. Compare its script ID to the active launcher ID.
- Run the verified file as it is: `/bin/sh <file>` on macOS and Linux; on Windows, the file is named
  `*.ps1` (Windows PowerShell's `-File` accepts no other extension) and run with
  `%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe -NoProfile -NonInteractive
  -ExecutionPolicy Bypass -File <file>`. Stdin is closed, and output goes to the update log.
- Contain the installer from its first instruction: on POSIX it starts as the leader of a new
  process group; on Windows the supervisor is already in a Job Object with
  `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` when it starts the installer. On timeout, kill the group
  (`SIGKILL`) or terminate the job. The install scripts never start detached processes or leave the
  group.
- Hold the per-home update lock as [updates.md](updates.md) step 5 describes, and report a successful update once per running session, on stderr
  and as an MCP `notifications/message` ([updates.md](updates.md)). A build with the updater
  advertises the `logging` capability in `initialize` and sends the notice with level `notice`,
  logger `redvig`, and the notice text as `data`. If the client set a higher minimum level with
  `logging/setLevel`, the notice goes to stderr only.
- An update failure never stops or slows the session. Errors are logged at most once per check.

## 4. What the binary does not do

It does not download modules, unpack archives, build URLs, or install system packages: that is the
install script's job. It does not edit agent or IDE configuration during install or update.
