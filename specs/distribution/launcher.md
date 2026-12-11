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
@setlocal EnableExtensions DisableDelayedExpansion& rem redvig launcher - managed by the redvig binary. Do not edit. redvig launcher version: <version> redvig installer id: <script-id> <padding>
@set "REDVIG_INSTALL_SCRIPT_ID=" <padding>& set "REDVIG_MODULES=redvig"& set "REDVIG_MODULE_REDVIG=%~dp0..\binaries\<core dir>\redvig.exe"& "%~dp0..\binaries\<core dir>\redvig.exe" %*
```

The Windows launcher is **exactly two lines of fixed size**: line 1 is 256 bytes and line 2 is
768 bytes, each including its CRLF, so every launcher is 1024 bytes. `<padding>` is the run of
spaces that makes up the size: on line 1 it ends the comment, and on line 2 it sits after the
closing quote of a `set "..."`, where `cmd.exe` ignores it. The binary refuses to write a launcher
whose lines do not fit.

- Line 1 turns on command extensions, which `%~dp0` needs, whatever the user's registry says, and
  carries the version and installer ID in its comment.
- Line 2 is the whole dispatch. The core is its **last command**, so `cmd.exe /c` returns the core's
  exit code; any command after it, even `goto :eof` or a `rem`, would replace that code.
- `cmd.exe` reads a batch file by byte offset and reopens it by name for each line. Because line 2
  starts at byte 256 and the file ends at byte 1024 in every launcher, an update that replaces
  `redvig.cmd` while a session runs leaves an old `cmd.exe` reading either the whole of a line 2 or
  the end of the file, never part of a line.
- The core path is written out on line 2 because `%VAR%` expands when the line is parsed, before
  its `set` runs.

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
  C:\Windows\System32\cmd.exe /d /e:on /v:off /s /c ""%USERPROFILE%\.redvig\bin\redvig.cmd" <args>"
  ```
  The first token is the absolute path of the system `cmd.exe`, as `install redvig` resolves it
  (`GetSystemDirectoryW` + `\cmd.exe`; `C:\Windows\System32\cmd.exe` on a default install), never a
  bare `cmd.exe`: process creation and Node search the working directory first, so an agent started
  in an untrusted checkout could otherwise run that checkout's `cmd.exe`.
  Everything after `/c` is **one** argument wrapped in an extra pair of quotes, which `/s` makes `cmd`
  strip exactly, so a quoted launcher path and quoted arguments both survive. `%USERPROFILE%` is written
  literally and expanded once by that `cmd.exe`, so a profile path containing `%` is never expanded
  a second time. This form is for programs that start a process directly. At an interactive
  `cmd.exe` prompt, which would expand the string once more, run the launcher itself:
  `redvig <args>` from `PATH`, or `"%USERPROFILE%\.redvig\bin\redvig.cmd" <args>`. Programs pass that
  string as a single argument (Node: `windowsVerbatimArguments: true`). This is the form written into
  agent configuration. `%*` then passes the arguments unchanged if they use only letters, digits,
  spaces (inside a pair of quotes), `-`, `=`, `/`, `\`, `:`, and `.`. Arguments with `%`, `!`, `&`, `|`, `^`, or embedded `"` are not supported.

The installer ID is recorded only in the `redvig installer id:` comment, which the binary reads
back from the file. The launcher never exports it. It clears any inherited `REDVIG_INSTALL_SCRIPT_ID`
before starting the core, so a process started through the launcher, and every child of that
process, never sees an installer ID. The only source of the variable is an install script handing off
to its own child. Without a recorded ID, the POSIX comment line is left out; on Windows only the `redvig installer id:` field is left out of line 1, whose padding keeps it at 256 bytes. The launcher version is for
display. See `install redvig` in [binary-contract.md](binary-contract.md).
