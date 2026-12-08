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

## One check

1. Download `install.sh.sig`, then `install.sh` (the equivalent `.ps1` files on Windows), with a
   cache-busting query and a 30 s timeout. Store them privately under `update/`.
2. Verify the signature over the script bytes. Then check the filename and recompute the script ID
   as described in [signing.md](signing.md). On failure, delete the files, log the reason, and stop.
   **An unsigned or badly signed script never runs.**
3. Read the installer ID recorded in the active launcher, then decide in this order:
   1. If it differs from the session's ID (the launcher's ID read when this `redvig mcp` started),
      another process has installed an update: send the restart notice once, then go on.
   2. If the active launcher has no ID, stop.
   3. If the verified ID equals the active launcher's ID, stop.
   4. Otherwise, go on to install.

   Version labels play no part in this decision.
4. Coordinate active checks using the marker files below. Re-read the active launcher ID before
   launching so that two sessions checking the same script avoid redundant installs.
5. Run the verified bytes unchanged with stdin closed. Use `/bin/sh <file>` on POSIX and
   `%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe -NoProfile -NonInteractive
   -ExecutionPolicy Bypass -File <file>` on Windows. Keep the `.ps1` extension. Send output to the
   update log. After one hour, terminate the full process tree.
6. Confirm that the successful install recorded the candidate ID with the launcher. Report the
   restart once per running session, on stderr and as an MCP notification. On failure, keep the
   existing launcher and log the failure. Remove the private downloads and own marker on every path.

**Markers:** use `update-<pid>-<script-id>` while installing. A marker is stale if its pid is dead
or it is older than 24 h. If multiple live contenders exist, the lowest pid proceeds. Remove
stale markers and logs older than 30 days. The launcher records the successful installation, so
a session can recognize it without keeping a permanent history of attempted IDs.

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
