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

Check the off switches before each network request and before starting the installer.

## Session ID

When `redvig mcp` starts, it reads the active launcher once. If the launcher's core path is the
running executable (compared after resolving links; case-insensitively on Windows), the launcher's
installer ID becomes the **session ID**. Otherwise another install replaced the launcher between
dispatch and startup: the session has no ID and is already stale, so its first check sends the
restart notice.

## One check

1. **Is this session stale?** Read the active launcher's installer ID and core path. If the ID
   differs from the session ID, or the session has none, another process has installed an update:
   send the restart notice once. This step comes before any download, so a failed download cannot
   hide the notice. If the active launcher has no ID, stop.
2. **Download** `install.sh.sig`, then `install.sh` (the equivalent `.ps1` files on Windows), with a
   cache-busting query and a 30 s timeout. Store them privately under `update/`.
3. **Verify** the signature over the script bytes. Then check the filename and recompute the script
   ID as described in [signing.md](signing.md). On failure, delete the files, log the reason, and
   stop. **An unsigned or badly signed script never runs.**
4. **Compare.** If the verified ID equals the active launcher's ID, stop. Version labels play no
   part in this decision.
5. **Lock.** Try to take the per-home update lock without waiting: an exclusive OS file lock on
   `~/.redvig/update/update.lock` (`flock` on POSIX, `LockFileEx` on Windows). If another process
   holds it, stop; the next check tries again. Under the lock, re-read the active launcher's ID and
   stop if it now equals the verified ID. Hold the lock until the installer and every process it
   started are gone. The OS releases the lock if the holder dies, so it never goes stale. The
   handle is not inherited by the installer.
6. **Run** the verified bytes unchanged with stdin closed. Use `/bin/sh <file>` on POSIX and
   `%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe -NoProfile -NonInteractive
   -ExecutionPolicy Bypass -File <file>` on Windows. Keep the `.ps1` extension. Send output to the
   update log. Start the installer in its own process group (POSIX) or in a Job Object created with
   kill-on-close before it runs (Windows); after one hour, kill the whole group or job.
7. **Report.** The atomic launcher replacement inside `install redvig` is the commit point: before
   it nothing has changed, after it the update has happened whatever the installer does next.
   After the installer exits or is killed, read the active launcher once more:
   - it records the candidate ID: the update is installed;
   - it records another ID: a different install superseded this one; the session is stale anyway;
   - it is unchanged: the update failed; log it and keep the existing launcher.

   In the first two cases send the restart notice once per running session, on stderr and as an MCP
   notification ([binary-contract.md](binary-contract.md) § 3). Reporting is best-effort and never
   changes the installation. Remove the private downloads on every path, then release the lock.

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
| No network, proxy, HTTP error, timeout | Nothing changes. Try again at the next check. |
| Bad signature, unknown key, bad header, wrong filename or script ID | The files are deleted and never run. |
| A module download, hash check, or unpack fails | No partial directory gets its final name. The script stops before the handoff, so the launcher is unchanged. |
| The new binary cannot start, or `install redvig` fails | The launcher still points at the old version and keeps the old script ID. The next check retries. |
| A broken release goes out | Publish a fixed release. Its script has a new ID, so every installation picks it up at its next check. |

Implementation is tracked in [#9](https://github.com/jonnyzzz/redvig/issues/9).
