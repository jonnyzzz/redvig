# Using redvig with a private repository

Before connecting an agent, decide whether redvig should keep a local copy of the source and which
tool results the agent may receive. You can make those decisions separately. A search that reads
straight from disk can still return source code to the agent.

## Choose where searches read from

By default, the first indexed search in a Git repository or worktree saves a copy of the searchable
source under `~/.redvig/index/` (`%USERPROFILE%\.redvig\index` on Windows). Each worktree has its
own index. The index can be about as large as the text in the checkout. Include this location when
you decide what to back up or sync.

To search without reading or updating that copy, set `REDVIG_NO_INDEX=1` in the environment of the
CLI or the MCP server. For example, in a POSIX shell:

```sh
REDVIG_NO_INDEX=1 redvig rg 'OrderService' src
```

To remove an existing index, stop calls that use this checkout. From the checkout, run
`redvig index clear` with indexing enabled. The lock file stays. Repeat for each worktree.
A later search can build the index again. If you also want future agent calls to read from disk,
set `REDVIG_NO_INDEX=1` in the client's server configuration and restart the MCP session.

See [how the index stores source](search.md#index) and the [redvig home directory](../distribution/home-layout.md).

## Decide what the agent can see

A CLI command prints its result to the terminal or the program that started it. When you connect
`redvig mcp`, your client starts a local process and exchanges requests and results over standard
input and output. A result can contain file paths, matching lines or the contents of a file.
Check which results your client sends to its model provider and which it keeps in history.

The IDE tool can do more than search. `ide run` executes Kotlin in the IDE with access to its APIs.
Review the permissions for this tool before enabling it in an agent. For example:

- `ide windows` can list window titles and project names across running IDEs.
- A run can report a dialog's text or an exception logged elsewhere in the same IDE. For unrelated
  projects, use separate IDE processes if you need to keep their diagnostics apart.
- `ide screenshot` can return both visible component text and an image. Check the target window and
  any foreground dialog before requesting a screenshot.

The CLI writes a screenshot to the requested file or a temporary PNG and prints its path. MCP can
return the image directly. Specifying a file also saves a copy. If the encoded image exceeds the
MCP image limit, redvig writes the PNG to disk and returns the path. Review and remove saved images
when you finish. Clearing the source index leaves those files and any copies held by your client
in place.

See [MCP calls](README.md#redvig-mcp) and [IDE windows and screenshots](../intellij/plugin.md#windows-screenshots-input-and-opening-projects).

## Control downloads and update checks

| Action | Network requests |
|---|---|
| Install redvig | The published commands fetch an installer from redvig.dev. It downloads the platform archives from GitHub Releases. |
| Run an installed release with `redvig mcp` | Eligible sessions periodically request the installer signature and script from redvig.dev. A verified change can trigger a new installation. |
| Run `redvig ide download` | The CLI checks the JetBrains releases feed and downloads the selected IDE archive and its checksum from JetBrains. |

To turn off automatic checks, set `REDVIG_NO_UPDATE=1` in the MCP server environment or create
the file `~/.redvig/no-update`. You can still install an update manually. This setting is independent
of indexing and explicit IDE downloads.

See [automatic updates](../distribution/updates.md) and [installation](../distribution/install-scripts.md).

## Share a diagnostic

For a public issue, start with the redvig version, operating system, IDE build and a small example
using synthetic names and data. Check paths, source excerpts, tool arguments, dialog text, images
and stack traces before attaching them. If a customer project is required to reproduce the problem,
agree on a transfer and deletion process with the project owner before sharing it.
