# Updates

An update runs the current installer from `redvig.dev`. The installed binary verifies its detached
post-quantum signature, checks its script ID, and runs the verified bytes if that ID differs from
the ID of the currently installed script. The binary knows nothing about modules, archive URLs, or
unpacking, so the update logic in an old version cannot go out of date.

## When

Only `redvig mcp` checks for updates. It first checks after 1–60 s, then every 3–8 h, with random
jitter. To update manually, rerun the install one-liner.

## Turning updates off

Auto-update is off when any of these applies:

- The file `~/.redvig/no-update` exists. Its contents are ignored.
- `REDVIG_NO_UPDATE` is `1`, `true`, `yes`, or `on`, ignoring case.
- The running binary is a development build, lacks the updater, or has no recorded installer ID.

The weekly usage event has its own switches ([../cli/telemetry.md](../cli/telemetry.md)): turning updates off does
not turn it off, nor the reverse.

Check the off switches before each network request and before starting the installer.

## Session ID

When `redvig mcp` starts, it reads the active launcher once:

- no launcher, or a launcher without a valid installer ID: auto-update is off for this session, and
  no restart notice is ever sent;
- a valid ID and a core path that is the running executable (compared after resolving links;
  case-insensitively on Windows): that ID is the **session ID**;
- a valid ID and a different core path: another install replaced the launcher between dispatch and
  startup. The session is already stale; its first check sends the restart notice.

## One check

1. **Is this session stale?** Read the active launcher's installer ID. If it has no valid ID,
   stop without a notice: there is no baseline to update from. If its ID differs from the session
   ID, or the session started stale, another process has installed an update: send the restart
   notice once, then go on. This step comes before any download, so a failed download cannot hide
   the notice.
2. **Download** `install.sh.sig`, then `install.sh` (the equivalent `.ps1` files on Windows), with a
   cache-busting query and a 30 s timeout. Store them in a private directory, `update/check-*/`; a
   check removes its own directory, and those older than 24 h that an ended session left behind.
   The download runs the system's `curl` (or `wget`) by absolute path, HTTPS only, with the
   environment of step 6 and without the user's `.curlrc`. The install scripts need the same tool,
   it knows the machine's proxy and certificates, and the signature makes the bytes trusted.
3. **Verify** the signature over the script bytes. Then check the filename and recompute the script
   ID as described in [signing.md](signing.md). On failure, delete the files, log the reason, and
   stop. **An unsigned or badly signed script never runs.**
4. **Compare.** If the verified ID equals the active launcher's ID, stop. Version labels play no
   part in this decision.
5. **Lock.** Try to take the per-home update lock without waiting: an exclusive OS file lock on
   `~/.redvig/update/update.lock` (`flock` on POSIX, `LockFileEx` on Windows). If another process
   holds it, stop; the next check tries again. Under the lock, re-read the active launcher's ID and
   stop if it has no valid ID or now equals the verified ID. The lock and the one-hour deadline
   always belong to a process that outlives `redvig mcp`: `redvig mcp` does not run the installer
   itself. On every OS it starts a **supervisor**, the same core binary in the internal mode
   `redvig update-run <file>`, detached from the agent (POSIX: a new session). The supervisor does
   this step itself, then step 6 under the lock: it verifies the script again, runs the installer,
   enforces the deadline, and ends everything the installer started. Then it releases the lock and
   exits with the outcome (`0` installed, `3` superseded, `1` failed, `2` skipped because the lock
   was held or the ID check stopped). `redvig mcp` waits for it and does step 7. If `redvig mcp`
   dies, the supervisor carries on to the end. The installer does not inherit the lock.

   So a lock never goes stale when `redvig mcp` dies: the installer still ends within the hour. If
   the supervisor itself is killed, the OS releases the lock and the next check may start a second
   installer next to the orphan, which is safe (below). The lock only
   saves redundant work. Safety does not depend on it: two installers at once are safe by design,
   because module publishing refuses an existing target and the launcher swap is atomic.
6. **Run** the verified bytes unchanged with stdin closed, in `~/.redvig/update/` as the working
   directory, with a **new environment** built from an allowlist instead of the inherited one. An
   agent started from a checkout (for example through `npm exec`) can carry checkout-controlled
   `PATH` entries, `TAR_OPTIONS`, `PSModulePath`, and similar inputs; none of them reach the
   installer.
   - Copied when set: `HOME`, `USER`, `LOGNAME`, `LANG`, `LC_*`, `TZ`, `TMPDIR`, `http_proxy`,
     `https_proxy`, `no_proxy` and their upper-case forms; on Windows also `USERPROFILE`,
     `USERNAME`, `LOCALAPPDATA`, `APPDATA`, `TEMP`, `TMP`, and `PROCESSOR_ARCHITECTURE`.
   - Set by the updater: `PATH` is `/usr/bin:/bin:/usr/sbin:/sbin` on POSIX. On Windows, the system
     directory comes from `GetSystemDirectoryW` and the Windows directory from
     `GetSystemWindowsDirectoryW`, never from inherited variables: `SystemRoot` and `windir` are
     that directory, `SystemDrive` is its drive, `PATHEXT` is `.COM;.EXE;.BAT;.CMD` (without it PowerShell
     does not wait for the core), `PATH` is the system directory, the Windows directory, and the system
     PowerShell directory, `PSModulePath` is only the system PowerShell `Modules` directory, and
     `powershell.exe` is started by its absolute path under the system directory.
   - In the updater fixture build only ([test-strategy.md](test-strategy.md)): `CURL_CA_BUNDLE` set to
     the test CA from `REDVIG_TEST_UPDATE_CA`, so the installer's `curl` trusts the archive fixture
     on macOS. Shipped builds never set it.
   - `REDVIG_UPDATE=1`, which tells `install redvig` to skip the `PATH` registration step: the first
     install already did it, and the fixed `PATH` would make it look missing.
   Everything else is dropped. Use `/bin/sh <file>` on POSIX and
   `<system directory>\WindowsPowerShell\v1.0\powershell.exe -NoProfile -NonInteractive
   -ExecutionPolicy Bypass -File <file>` on Windows. Keep the `.ps1` extension. Send output to the
   update log. On POSIX the installer leads its own process group. On Windows the supervisor puts itself
   in a kill-on-close Job Object before it starts the installer, so every process is in the job from its
   first instruction. After one hour, kill the whole group or job (on Windows the supervisor ends with
   it, which releases the lock).
7. **Report.** The atomic launcher replacement inside `install redvig` is the commit point: before
   it nothing has changed, after it the update has happened whatever the installer does next.
   After the installer exits or is killed, read the active launcher once more:
   - it records the candidate ID: the update is installed;
   - it records another ID: a different install superseded this one; the session is stale anyway;
   - it is unchanged: the update failed; log it and keep the existing launcher.

   Remove the private downloads on every path, then release the lock. In the first two cases
   `redvig mcp` sends the restart notice once per running session, on stderr and as an MCP
   notification ([binary-contract.md](binary-contract.md) § 3). Reporting is best-effort and never
   changes the installation.

The updater keeps no history of attempted IDs: the launcher records the successful installation.
Remove update logs older than 30 days.

**Restart notice:** `redvig <version> is installed - restart your agent session to use it.`
The version is for display. Session requests continue while the updater runs.

An older, validly signed script with different contents is still eligible: the updater compares
IDs for equality and never orders releases. The rollback and flicker this allows are accepted; see
[signing.md](signing.md) § Accepted: rollback and flicker.

## Fallback

The installed version keeps working whatever fails:

| Failure | Result |
|---|---|
| No network, proxy, HTTP error, download timeout | Nothing changes. Try again at the next check. |
| The installer times out | It is killed. If the launcher was already replaced, the update is installed (step 7); otherwise nothing changed and the next check retries. |
| Bad signature, unknown key, bad header, wrong filename or script ID | The files are deleted and never run. |
| A module download, hash check, or unpack fails | No partial directory gets its final name. The script stops before the handoff, so the launcher is unchanged. |
| The new binary cannot start, or `install redvig` fails | The launcher still points at the old version and keeps the old script ID. The next check retries. |
| A broken release goes out | Publish a fixed release. Its script has a new ID, so every installation picks it up at its next check. |
