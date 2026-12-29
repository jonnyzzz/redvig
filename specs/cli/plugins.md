# Plugins for coding agents

`redvig install claude` puts a redvig plugin into Claude Code, `redvig install codex` into Codex.
`redvig uninstall claude` and `redvig uninstall codex` remove it. Nothing is downloaded.

## What happens

1. redvig writes a folder, `~/.redvig/plugins/<agent>/`: a marketplace with one plugin, `redvig`.
2. The agent's own command, found in an absolute directory of `PATH`, installs it for the user:
   `plugin marketplace add FOLDER`, then `plugin install redvig@redvig` (Codex: `plugin add`).

redvig never edits the settings of an agent. When a step fails, it prints the command and what the agent said, and exits 1.
Installing again renews the folder and is safe. Uninstalling removes the plugin, the marketplace, and the folder; a
plugin that the user has already removed in the agent is no error.

## What is in it

| | Claude Code | Codex |
|---|---|---|
| skill `find-code`: when to use `refs`, `def`, and `rg` | for the MCP tools | for the shell command |
| MCP server | `~/.redvig/bin/redvig mcp`, the launcher | none |

- **Codex gets no MCP server**: in our tests it was faster with the command in its shell.
- **The user's own MCP server named `redvig`** in Claude Code stays. Then the plugin brings only the skill, and redvig says so.
- **No hooks.** A long instruction at the start of each session costs tokens, and a hint did not help in our experiments.
- The launcher always starts the current redvig, so an update of redvig needs no update of the plugin.
  The version of the plugin is raised when its files change.

The texts are in `cli/redvig/plugins/`.

## Tests without a model

`//cli:agent_plugins_test` installs both plugins with an agent that only writes down its calls, starts the MCP server
as the plugin names it, and checks that each command named in a skill exists. `//cli:agent_calls_test` holds the calls
that agents really made, with their complete answers. CI runs both on macOS, Linux, and Windows. A new behavior of an
agent is recorded once, with a small model at low effort, and then becomes a call in that table.
