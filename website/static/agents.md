# redvig for AI agents

redvig is a command-line tool that searches code fast in large Git repositories. It knows declarations and their uses, not only text. It needs no IDE, no MCP configuration, and no account.

Use it when you look for where something is declared, who uses it, or where a text occurs, and the repository is large. In a small repository, `grep` is as good.

## Install

You need a shell, network access to redvig.dev and github.com, and permission to run an installer in this environment. If your user has not asked for it, ask first.

1. Is it there already? `~/.redvig/bin/redvig --version`
2. macOS on Apple silicon, Linux on x64 or arm64: `curl -fsSL https://redvig.dev/install.sh | sh`
3. Windows on x64 or arm64, in PowerShell: `irm https://redvig.dev/install.ps1 | iex`

It installs into `~/.redvig`, needs no administrator rights, and adds a link or a PATH entry for later shells. In this shell, call `~/.redvig/bin/redvig` (Windows: `%USERPROFILE%\.redvig\bin\redvig.cmd`). Below, `redvig` stands for that path.

## Use

Run it inside the Git repository. All commands but `index` and `ide` only read.

| Question | Command |
|---|---|
| Where is a name declared? | `redvig def schedule` |
| The same, for a name at a place in a file | `redvig def FILE:LINE:COL` |
| Who uses it? | `redvig refs tcp_sendmsg` |
| Only calls, or only implementations and subclasses | `redvig refs -k call NAME`, `redvig refs -k inherit NAME` |
| Declarations by a pattern, a kind, and a directory | `redvig symbols -k function '^schedule$' kernel/sched` |
| What is in this file? | `redvig outline FILE...` |
| Code of a shape | `redvig code 'kmalloc($SIZE, GFP_ATOMIC)'` |
| A text or a regex | `redvig rg PATTERN [PATH]`, with the options of ripgrep |

`redvig --help` lists all commands, and `redvig COMMAND --help` the options of one.

## Good to know

- The first command in a repository builds an index in `~/.redvig/index`. That takes seconds in most repositories. In the Linux kernel, the first `def`, `refs`, or `symbols` can take a minute and 3 GB of memory on a small machine, and the index takes 2.4 GB of disk. Later answers are fast, and the index follows your edits.
- `redvig index clear` deletes the index of a repository. `REDVIG_NO_INDEX=1` searches without one.
- Declarations and uses work in Java, Kotlin, C, C++, Go, Python, JavaScript, TypeScript, and Rust. Text search works in every language.
- `refs -k inherit` lists all levels: also the classes below the classes it finds.
- `refs` names the function around each use and its lines, from the syntax tree: `call in Shop.sell (8-13)`. You need not open the file to check that.
- `def` takes a qualified name, such as `UserProvider.addUser`, but does not look into supertypes. `refs` takes only the last part, `addUser`.
- Tests are included. Give `refs` the directories you want, or leave tests out with `--no-tests`.
- Names are matched, not types: `refs` can show uses of another declaration with the same name. After the uses come the other lines that have the word, such as in macros and comments. The first line says when `rg -w NAME` finds no more: then the answer is complete.
- redvig sends usage statistics at most once a week, and none of your code. `REDVIG_ANALYTICS=0` turns that off: https://redvig.dev/privacy/

## Optional: MCP and JetBrains IDEs

A stdio MCP server, `~/.redvig/bin/redvig mcp`, has `refs`, `def`, `symbols`, `outline`, `code`, `package`, `rg`, and `ide` as tools:

- Claude Code: `claude mcp add --scope user redvig -- ~/.redvig/bin/redvig mcp`
- Codex: `codex mcp add redvig -- ~/.redvig/bin/redvig mcp`

`redvig ide` works with a running JetBrains IDE of the user. `redvig ide guide` explains it.

## If something fails

- `redvig: command not found`: use the full path from above.
- The installer names a missing program, such as `curl` or `tar`: install it, and run the installer again.
- The platform is not supported: there is no build for macOS on Intel. Use a Linux workspace.
- Anything else: https://github.com/jonnyzzz/redvig/issues

## Links

- Installers: https://redvig.dev/install.sh and https://redvig.dev/install.ps1
- Releases: https://github.com/jonnyzzz/redvig/releases
- Source, and the contract of each command: https://github.com/jonnyzzz/redvig and https://github.com/jonnyzzz/redvig/tree/main/specs/cli
