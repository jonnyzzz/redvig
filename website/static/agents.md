# redvig for AI agents

redvig is a command-line tool that answers questions about the code of a Git repository from an index. It knows declarations and their uses, not only text. It needs no IDE, no MCP configuration, and no account.

**It helps** in a large repository, when you ask who calls or implements something, where a name is declared, or where a text occurs.

**Use something else** when:

- the repository is small: `grep` does the job without an index;
- you know the file: read it;
- a C macro makes the declaration, as `SYSCALL_DEFINE3(read, ...)` does: `def` does not find it, so search the text;
- you need the exact overload: ask an IDE.

## Which command

Run it inside the repository. These commands only read your files.

| Question | Command |
|---|---|
| Who uses it? | `redvig refs NAME [DIR...]` |
| Who calls it? | `redvig refs -k call NAME` |
| Who uses it on this type? (Java) | `redvig refs Type.name` |
| What implements or extends it, at all levels? | `redvig refs -k inherit NAME` |
| Where is it declared? | `redvig def NAME`, `redvig def Type.member` |
| What does the name at this place mean? | `redvig def FILE:LINE:COL` |
| Which declarations fit a pattern? | `redvig symbols -k function '^schedule$' kernel/sched` |
| What is in this file? | `redvig outline FILE...` |
| Where is code of this shape? | `redvig code 'kmalloc($SIZE, GFP_ATOMIC)'` |
| Where is this text or regex? | `redvig rg -n PATTERN [PATH]`, with most options of ripgrep |

`--no-tests` leaves tests out of `refs`. `redvig COMMAND --help` has the other options.

## When one call is enough

The whole answer to `redvig refs -k call NewSchedulerCommand` in Kubernetes:

```
3 uses of the name NewSchedulerCommand; 1 declaration has it; 2 other lines have the word (2 comment), and rg -w NewSchedulerCommand finds no more
cmd/genkubedocs/gen_kube_docs.go:71: call in main (37-93): scheduler := schapp.NewSchedulerCommand()
cmd/genman/gen_kube_man.go:88: call in main (41-118): scheduler := schapp.NewSchedulerCommand()
cmd/kube-scheduler/scheduler.go:30: call in main (29-33): command := app.NewSchedulerCommand()
```

- `finds no more`, or `finds no other line`: each line with the word is accounted for, in the directories that you gave. `rg -w NAME` adds nothing. With `--no-tests` or `-g`, this counts only the files that are left.
- `call in main (37-93)` is the function around the use, and its lines. No need to open the file.

Look further when:

- the first line does not say that, as for very common names and with `-t` or `-p`;
- the last line says `28 more`, with the `rg` command that shows them;
- the first line says that several declarations have the name: uses of all of them are listed. In Java, ask `refs Type.name`; else compare the paths;
- you used `-k call` and the function can be passed as a value: `.sendmsg = tcp_sendmsg` is a use, but no call. `refs` without `-k` shows it;
- lines are marked `macro` or `not parsed`: they can be uses.

## Install

If your user has not asked for redvig, ask first: this runs an installer from the network.

1. Is it there? `~/.redvig/bin/redvig --version`
2. macOS on Apple silicon, Linux on x64 or arm64: `curl -fsSL https://redvig.dev/install.sh | sh`
3. Windows on x64 or arm64, in PowerShell: `irm https://redvig.dev/install.ps1 | iex`

It installs into `~/.redvig` without administrator rights, and adds a link or a PATH entry for later shells. In this shell, call `~/.redvig/bin/redvig` (Windows: `%USERPROFILE%\.redvig\bin\redvig.cmd`).

- The first search builds an index in `~/.redvig/index`. With `refs` or `def` it took 4 s in Keycloak, 65 s in Linux (0.9.1, 6 cores). Later answers follow your edits. On macOS, with 50,000 files or more, a rare edit is missed for up to 10 minutes.
- `redvig index clear` deletes the index.
- Usage statistics are off until the user says yes (0.14+). Run `redvig telemetry on` only after a yes. https://redvig.dev/privacy/

## Limits

- `refs`, `def`, `symbols`, `outline`, and `code` know Java, Kotlin, C, C++, C#, Go, Python, JavaScript, TypeScript, and Rust. `rg` works in every language, and in source files over 2 MB.
- Files in `.gitignore` are skipped. `rg --no-ignore` searches them.
- `refs Type.name` sorts the uses in Java (0.17+): surely that type, maybe, not known. Elsewhere it is `refs name`.

## Optional: MCP and JetBrains IDEs

`~/.redvig/bin/redvig mcp` is a stdio MCP server with these commands, `package`, and `ide`. It updates redvig too; else run the installer again. Adding it changes the configuration of your user, so ask.

- `claude mcp add --scope user redvig -- ~/.redvig/bin/redvig mcp`
- Codex: `~/.redvig/bin/redvig install codex` adds a plugin.

`redvig ide guide` explains the work with a running JetBrains IDE.

## If something fails

- `command not found`: use the full path.
- A missing program, such as `curl` or `tar`: install it, and run the installer again.
- macOS on Intel has no build.
- Anything else: https://github.com/jonnyzzz/redvig/issues
