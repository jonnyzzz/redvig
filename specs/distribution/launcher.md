# Launcher

`~/.redvig/bin/redvig` (`redvig.cmd` on Windows) is the fixed entry point. `PATH` and agent
registrations point here, never at a module directory, so they survive every update. The **binary**
writes the launcher; install scripts never do.

```sh
#!/bin/sh
# redvig launcher - managed by the redvig binary. Do not edit.
# redvig launcher version: <version>
# redvig installer id: <script-id>
unset REDVIG_INSTALL_SCRIPT_ID
REDVIG_MODULES='redvig'; export REDVIG_MODULES
REDVIG_MODULE_REDVIG='<core binary>'; export REDVIG_MODULE_REDVIG
exec '<core binary>' "$@"
```

```bat
@setlocal EnableExtensions DisableDelayedExpansion
@set "REDVIG_INSTALL_SCRIPT_ID="& set "REDVIG_MODULES=redvig"& set "REDVIG_MODULE_REDVIG=%~dp0..\binaries\<core dir>\redvig.exe"& "%~dp0..\binaries\<core dir>\redvig.exe" %*& goto :eof
rem redvig launcher - managed by the redvig binary. Do not edit.
rem redvig launcher version: <version>
rem redvig installer id: <script-id>
```

Line 1 is the same bytes in every launcher: it turns on command extensions, which `%~dp0` and
`goto :eof` need, whatever the user's registry says. Line 2 is the whole dispatch, ending in
`goto :eof`; the comments follow it and never run. `cmd.exe` reads a batch file by byte offset and
reopens it by name, so an update that replaces `redvig.cmd` while a session runs must not leave
anything for the old `cmd.exe` to read: line 2 starts at the same offset in every launcher, it is
parsed whole before the core starts, and `goto :eof` ends the batch without reading further,
keeping the core's exit code. The core path is written out on line 2 because `%VAR%` expands when
the line is parsed, before its `set` runs.

- **POSIX:** absolute paths as single-quoted literals (`'` is written as `'\''`). The file is UTF-8, so
  any home path works.
- **Windows:** paths are relative to the launcher's own folder (`%~dp0` = `...\.redvig\bin\`). Module
  directory names and in-archive paths are ASCII, so the file is pure ASCII and works for any user
  profile name, including non-ASCII ones, with no code-page issues.
- The launcher writes nothing to stdout. The Windows launcher does not start PowerShell.
- **Arguments:** the POSIX launcher passes `"$@"` exactly.
- **Windows callers** cannot start a `.cmd` file directly (`CreateProcess` needs `cmd.exe` for batch
  files). Agent registrations and any other program start it as:
  ```
  cmd.exe /d /s /c ""<USERPROFILE>\.redvig\bin\redvig.cmd" <args>"
  ```
  Everything after `/c` is **one** argument wrapped in an extra pair of quotes, which `/s` makes `cmd`
  strip exactly, so a quoted launcher path and quoted arguments both survive. Programs pass that
  string as a single argument (Node: `windowsVerbatimArguments: true`). This is the form written into
  agent configuration. `%*` then passes the arguments unchanged if they use only letters, digits,
  spaces (inside a pair of quotes), `-`, `=`, `/`, `\`, `:`, and `.`. Arguments with `%`, `!`, `&`, `|`, `^`, or embedded `"` are not supported.

The installer ID is recorded only in the `redvig installer id:` comment, which the binary reads
back from the file. The launcher never exports it. It clears any inherited `REDVIG_INSTALL_SCRIPT_ID`
before starting the core, so a process started through the launcher, and every child of that
process, never sees an installer ID. The only source of the variable is an install script handing off
to its own child. Without a recorded ID, the comment line is left out. The launcher version is for
display. See `install redvig` in [binary-contract.md](binary-contract.md).
