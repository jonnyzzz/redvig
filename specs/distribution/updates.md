# Updates

An update runs the current installer from `redvig.dev`. The installed binary verifies its detached
post-quantum signature, checks its script ID, and runs the verified bytes if that ID differs from
the ID of the currently installed script.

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
   as described in [signing.md](signing.md). On failure, log the reason and stop.
3. Read the installer ID stored with the active launcher. If the verified ID equals it, stop. If
   the active launcher has a different ID from the running session, tell that session to restart.
   If there is no installed ID to compare, stop. Version labels play no part in this decision.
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

An older, validly signed script with different contents is still eligible. An update failure
leaves the active install available. The next scheduled check retries.
Implementation is tracked in [#9](https://github.com/jonnyzzz/redvig/issues/9).
