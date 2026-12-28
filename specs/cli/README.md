# redvig CLI

The `redvig` binary is the whole runtime. It is small, has few commands, and never prompts. This file
defines the command surface for v1. The distribution rules ([../distribution/binary-contract.md](../distribution/binary-contract.md))
are what each command owes.

## Global rules

- **Stdout:** diagnostics never go to stdout. In `redvig mcp`, stdout carries only MCP frames. Every
  message is on stderr, except the payload of a command (`--version`, `--help`, the search commands).
- **Stdin:** `install redvig` never reads stdin and never prompts. `mcp` reads stdin only as MCP.
- **Exit codes:** `0` success; `1` a runtime failure (an install error, an internal error); `2` usage
  error (unknown command, bad arguments, missing required argument). A test may not turn a `2` into a
  `1`.
- **Home:** always `~/.redvig` (`%USERPROFILE%\.redvig`); the literal appears once in the code.
- **Version:** `--version` prints the effective build version. CI appends the suffix to the
  base major in `cli/VERSION`. Local builds use `<major>-dev`. See [rust.md](rust.md).

## Commands

| Command | Args | Output | Exit | Notes |
|---|---|---|---|---|
| `redvig --version` / `redvig -V` | none | the version on stdout | 0 | A dev build prints its version string as-is; no auto-update |
| `redvig --help` / `redvig -h` / `redvig help` | none | the usage text on stdout | 0 | The usage lists the commands below |
| `redvig mcp` | none | MCP frames on stdout, diagnostics on stderr | 0 | stdio MCP server, see below. The only long-lived command |
| `redvig rg`, `grep`, `find`, `ls`, `cat`, `head`, `tail`, `sed`, `wc`, `index` | as the tool of that name | its result on stdout | as the tool; 2 for an unsupported option | The search and viewing commands, also the MCP tools: [search.md](search.md) |
| `redvig code` | a piece of code with placeholders, paths | the lines of each match | 0; 1 nothing found; 2 usage | Search by the shape of code: [code.md](code.md) |
| `redvig search` | a description in English, paths | the best places with their lines | 0; 1 nothing found; 2 usage | Search by what code does, a prototype: [describe.md](describe.md) |
| `redvig outline`, `symbols`, `def`, `refs`, `package` | a file, a name, or `FILE:LINE:COL` | declarations and uses, a line each | 0; 1 nothing found; 2 usage | Symbols of source files in nine languages, also the MCP tools: [symbols.md](symbols.md) |
| `redvig ide [list]`, `ide install [IDE_PATH]`, `ide download [PRODUCT]`, `ide start [IDE] [PROJECT]`, `ide run [--project P] [--pid N] [--timeout S] [--allow-dialogs] -e CODE \| FILE \| -` | see left | the running IDEs; the installed plugin; where the IDE is, and what the user does next; what the code prints | 0; 1 the code, the download, or the start failed; 2 usage | Gets and starts a JetBrains IDE and runs Kotlin inside it, also the MCP tool `ide`: [plugin.md](../intellij/plugin.md) |
| `redvig ide guide [NAME]` | none | the guides by topic; the text of one guide | 0; 2 no such guide | Articles for agents with tested code, also through the MCP tool: [guides.md](../intellij/guides.md) |
| `redvig ide open [--pid N] [--timeout S] DIR`, `ide windows [--pid N] [--timeout S]`, `ide screenshot [--window ID \| --project P] [--pid N] [--timeout S] [FILE]`, `ide input --window ID [--pid N] [--timeout S] SEQUENCE` | see left | the opened project; the windows; the components of a window and the path of its PNG; how many steps were sent | 0; 1 the IDE could not do it, or the project waits for the user to answer a dialog; 2 usage | Over MCP, `screenshot` returns the image itself: [plugin.md](../intellij/plugin.md#windows-screenshots-input-and-opening-projects) |
| `redvig install redvig` | none | launcher path and the MCP command line on stderr | 0 | the binary-contract, see [../distribution/binary-contract.md](../distribution/binary-contract.md) §2 |
| `redvig update-run <file>` | internal | nothing on stdout | 0 installed, 3 superseded, 1 failed, 2 skipped | Started by `redvig mcp` as the update supervisor ([../distribution/updates.md](../distribution/updates.md) step 5). Not in the help text |
| `redvig verify-script <file>` | a script path | the script ID on stdout | 0 valid, 1 invalid, 2 usage | Release tooling. Reads `<file>.sig` and runs the updater's own checks offline: the signature against the built-in keys, the filename, the header, and the script ID ([../distribution/signing.md](../distribution/signing.md)). Never runs the script and never touches the network. |

## `redvig mcp`

The server uses newline-delimited JSON-RPC 2.0 over stdio. Stdout carries only MCP frames.

- `initialize` → `protocolVersion`, a `capabilities` object, a `serverInfo` block naming the
  binary and its version, and `instructions` for the agent ([search.md](search.md) § MCP). The supported revisions are `2025-11-25`, `2025-06-18`, and `2025-03-26`:
  echo the requested one when it is in that list, otherwise answer `2025-11-25`. The
  capabilities are `{"tools": {}}`; a build with the updater adds `"logging": {}` and accepts
  `logging/setLevel`, for the restart notice
  ([../distribution/binary-contract.md](../distribution/binary-contract.md) § 3).
- `tools/list` → `rg`, `outline`, `symbols`, `def`, `refs`, `package`, `code`, and `ide` ([search.md](search.md) § MCP).
- `tools/call` → runs one of them, or another search or viewing command, in its own thread: a long search delays no other answer.
- `notifications/cancelled` → stops the call with that `requestId`, which then gets no answer. An `ide` call
  closes its connection, and the IDE cancels the code
  ([plugin.md](../intellij/plugin.md) § Dialogs, logged exceptions, and cancelling); a call that still
  compiles stops after that. A search stops at its next output or group of files, and
  `ide download` stops and deletes what it has.
- `ping` → `{}`.

A release also sends one small usage event, at most once a week, and never waits for it: [telemetry.md](telemetry.md).

Accept `notifications/initialized` silently. No notification receives a response. An
unknown method on a request with an ID gets `-32601`. The process exits `0` on clean stdin EOF.
Agent registration is a later PR. See
[../distribution/updates.md](../distribution/updates.md) and
[../distribution/binary-contract.md](../distribution/binary-contract.md).

## `redvig install redvig` — output

After a successful install it prints, on stderr and nothing else: the launcher path
(`~/.redvig/bin/redvig`, or `%USERPROFILE%\.redvig\bin\redvig.cmd` on Windows) and the MCP command
line — `<launcher> mcp` (Windows:
`C:\Windows\System32\cmd.exe /d /e:on /v:off /s /c ""%USERPROFILE%\.redvig\bin\redvig.cmd" mcp"`, with the absolute path of the system `cmd.exe`). That is the only "next steps" text.
It never prints a command that is not in v1. A PATH warning, the new-terminal notice, and the
one warning about a malformed `REDVIG_INSTALL_SCRIPT_ID` are allowed on stderr and are not "next
steps" text. The install scripts print nothing more.

## `redvig install <x>` — unknown target

Agent registration is a separate explicit command, not part of the install, and it is not in v1: it
is not in the help text, not in the usage line, and not in the install output. `redvig install <x>`
for any `x` other than `redvig` — any name, anything — is not an install target: it prints
`ERROR: unknown install target: <x>` plus the usage text on stderr and exits `2`. `redvig install`
with no argument at all is a missing-argument usage error: the usage text on stderr, exit `2`.

## `redvig --help` and unknown commands

Usage text is short: the command list, one line per command, the usage event with its off switches, and the exit-code rules. An unknown
command prints that usage text on stderr and exits `2`. There is no crash path for a bad command, a
usage error, or an unknown argument.

## Arguments and options

The search commands have the options of the tools they are named after ([search.md](search.md)). No other
command takes options in v1, except the two that are global and always honoured:

- `--version` / `-V`: print the version and exit.
- `--help` / `-h`: print usage and exit.

Anything else is a usage error: exit `2` with usage on stderr. There is no `--no-updates`, no
`--json`, no `init`, no `backend`, no `config` — those choices belong to the product, not to v1.

## Tests

Every rule here has a test in [../distribution/test-strategy.md](../distribution/test-strategy.md):
the version and help output, the exit codes, the MCP answers and the error for any other
method, the unknown-install-target refusal, and the stdout/stderr split on every path.
