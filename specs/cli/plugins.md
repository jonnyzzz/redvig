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

One MCP server for both agents: `~/.redvig/bin/redvig mcp`, by its full path. The server tells the model when to use its
tools, in its `instructions` (`cli/redvig/src/tools/brief.rs`), and both agents pass them on.

- **No skill.** Codex 0.180.0 gives the model only the name and path of a skill, not its description. In 14 runs with a skill
  alone, Codex never called redvig; with the server it did in 12 of 14. In Claude Code the skill made no difference.
- **No `alwaysLoad`.** Claude Code shows the tools of a server after a search. Showing them at once took more tokens, and
  the agent used redvig about as often.
- **No hooks.** A long instruction at the start of each session costs tokens, and a hint did not help in our experiments.
- **No change of the user's files**, such as `AGENTS.md`. A user can add lines there for the shell command.
- **The user's own MCP server named `redvig`** stays. The plugin would add nothing, so redvig says so and installs nothing.
- The launcher always starts the current redvig, so an update of redvig needs no update of the plugin.
  The version of the plugin is raised when its files change.

## Tests without a model

`//cli:agent_plugins_test` installs both plugins with an agent that only writes down its calls, starts the MCP server
as the plugin names it, and checks that each tool named in its instructions exists. `//cli:agent_calls_test` holds the calls
that agents really made, with their complete answers. CI runs both on macOS, Linux, and Windows. A new behavior of an
agent is recorded once, with a small model at low effort, and then becomes a call in that table.
`benchmarks/plugins` runs the real agents in a container.
