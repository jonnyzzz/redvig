# The plugin for Codex

`redvig install codex` puts a redvig plugin into Codex, and `redvig uninstall codex` removes it. Nothing is downloaded.

## What happens

1. redvig writes a folder, `~/.redvig/plugins/codex/`: a marketplace with one plugin, `redvig`.
2. `codex`, found in an absolute directory of `PATH`, installs it for the user:
   `codex plugin marketplace add FOLDER`, then `codex plugin add redvig@redvig`.

redvig never edits the settings of an agent. When a step fails, it prints the command and what Codex said, and exits 1.
Installing again renews the folder and is safe. Uninstalling removes the plugin, the marketplace, and the folder; a
plugin that the user has already removed in Codex is no error.

## What is in it

One MCP server: `~/.redvig/bin/redvig mcp`, by its full path. The server tells the model when to use its tools, in its
`instructions` (`cli/redvig/src/tools/brief.rs`), and Codex passes them on.

- **No skill.** Codex 0.180.0 gives the model only the name and path of a skill, not its description. In 14 runs with a skill
  alone, Codex never called redvig; with the server it did in 12 of 14.
- **No hooks.** A long instruction at the start of each session costs tokens, and a hint did not help in our experiments.
- **No change of the user's files**, such as `AGENTS.md`. A user can add lines there for the shell command.
- **The user's own MCP server named `redvig`** stays. The plugin would add nothing, so redvig says so and installs nothing.
- The launcher always starts the current redvig, so an update of redvig needs no update of the plugin.
  The version of the plugin is raised when its files change.

## Why only Codex

A plugin goes out only when it helps. In 360 runs on questions about large repositories, on an open-weights model at low
effort, Codex with the plugin took 17% less time than without redvig, and Claude Code took 18% more. So for Claude Code
there is no plugin. `claude mcp add` still adds the MCP server.

## Tests without a model

`//cli:agent_plugins_test` installs the plugin with a Codex that only writes down its calls, starts the MCP server
as the plugin names it, and checks that each tool named in its instructions exists. `//cli:agent_calls_test` holds the calls
that agents really made, with their complete answers. CI runs both on macOS, Linux, and Windows. A new behavior of an
agent is recorded once, with a small model at low effort, and then becomes a call in that table.
`benchmarks/plugins` runs the real agents in a container.
