# redvig

<a href="https://buy.stripe.com/00wbJ29Z91v6fWd7ZnaZi0d"><img align="right" src="brand/assets/coffee.svg" alt="Treat me to a coffee" height="20"></a>

**Faster coding agents in large repositories.** Website: **[redvig.dev](https://redvig.dev/)**

[![redvig: faster coding agents in large repositories. Finding a name in intellij-community takes ripgrep 3,518 ms, and redvig 31 ms](website/static/assets/preview.png)](https://redvig.dev/)

redvig indexes the text, declarations, and uses in your Git repository. Then your agent finds the likely callers of a function with one command, and sees the matching lines. It is a command-line tool and an MCP server, for the agent and the model that you already have. It runs on your machine and needs no IDE and no account.

[Benchmarks](https://redvig.dev/benchmarks/) · [Search](https://redvig.dev/search/) · [Languages](https://redvig.dev/languages/) · [For AI agents](https://redvig.dev/agents.md) · [Pricing](https://redvig.dev/pricing/) · [Investors](https://redvig.dev/investors/) · [Releases](https://github.com/jonnyzzz/redvig/releases)

## Install

macOS on Apple silicon, and Linux on x64 or arm64:

```sh
curl -fsSL https://redvig.dev/install.sh | sh
```

Windows on x64 or arm64, in PowerShell:

```powershell
irm https://redvig.dev/install.ps1 | iex
```

It installs into `~/.redvig` and needs no administrator rights. Or paste this into the chat of your agent:

> Read https://redvig.dev/agents.md. If redvig is not installed, ask me before you install it. Then pick a function from my current changes, and show me its likely callers with file and line. If there are no changes, ask me for a name.

To connect redvig as an MCP server to Claude Code:

```sh
claude mcp add --scope user redvig -- ~/.redvig/bin/redvig mcp
```

To Codex, as a plugin (`redvig uninstall codex` removes it):

```sh
~/.redvig/bin/redvig install codex
```

## What it answers

Run it inside a Git repository. The first search builds the index for text, and the first question about code builds the one for code. Later answers follow your edits.

| Question | Command |
|---|---|
| Who uses it? | `redvig refs NAME` |
| Who calls it? | `redvig refs -k call NAME` |
| Who uses the method of this type? In Java | `redvig refs Type.name` |
| What implements or extends it, at all levels? | `redvig refs -k inherit NAME` |
| Where is it declared? | `redvig def NAME` |
| Which declarations fit a pattern? | `redvig symbols PATTERN` |
| What is in this file? | `redvig outline FILE` |
| Which files are in this package? | `redvig package NAME` |
| Where is code of this shape? | `redvig code 'kmalloc($SIZE, GFP_ATOMIC)'` |
| Where is this text or regex? | `redvig rg PATTERN`, with most options of ripgrep; others are an error |

redvig has two indexes: one for text, and one for code. The second has what each file declares, and where each name is used: 5.9 million declarations and 23 million uses in Linux.

Text search works in any language. The commands for declarations and uses know Java, Kotlin, C, C++, C#, Go, Python, JavaScript, TypeScript, and Rust.

An answer has the matching lines, and the function around each of them. This is `redvig refs -k call NewSchedulerCommand` in Kubernetes:

```
3 uses of the name NewSchedulerCommand; 1 declaration has it; 2 other lines have the word (2 comment), and rg -w NewSchedulerCommand finds no more
cmd/genkubedocs/gen_kube_docs.go:71: call in main (37-93): scheduler := schapp.NewSchedulerCommand()
cmd/genman/gen_kube_man.go:88: call in main (41-118): scheduler := schapp.NewSchedulerCommand()
cmd/kube-scheduler/scheduler.go:30: call in main (29-33): command := app.NewSchedulerCommand()
```

More of what it does:

- **Which one is meant.** When up to eight declarations share a name, `refs` numbers them, and a use has the number of its own where the code shows it. Kubernetes has four called `NewPod`, and each of the 145 uses says which one it means.
- **Only what you asked for.** Limit an answer to a directory, a package (`-p`), a language (`-t`), or files (`-g`), or leave out the tests with `refs --no-tests`. `refs` and `def` take several names in one call, and `outline` several files.
- **Commands that your agent knows.** `redvig grep` and `redvig find` use the index too. `ls`, `cat`, `head`, `tail`, `sed -n`, and `wc` are there as well: they read the file itself, and change none.
- **Fast worktrees.** A new Git worktree takes over the matching parts of an index of the same repository.
- **Command line and MCP.** `redvig mcp` has `rg`, `refs`, `def`, `symbols`, `outline`, `package`, `code`, and `ide` as tools, with the same answers as in a shell, up to 60,000 bytes each.
- **Signed updates.** `redvig mcp` installs new releases itself, and only with our signature.

## What we measured

Finding a name in the whole repository, with the index built and the files in memory. The first two times are for the same text search. `redvig refs` also says what each use is, and which function it is in:

| Repository | Files | ripgrep | redvig | `redvig refs` |
|---|---|---|---|---|
| Chromium | 526,658 | 6,036 ms | 40 ms | 138 ms |
| intellij-community | 298,191 | 3,612 ms | 26 ms | 50 ms |
| LLVM | 196,222 | 1,195 ms | 30 ms | 119 ms |
| Kotlin | 121,936 | 921 ms | 29 ms | 56 ms |
| Linux | 98,261 | 568 ms | 25 ms | 26 ms |
| OpenJDK | 72,406 | 547 ms | 29 ms | 29 ms |
| .NET runtime | 57,928 | 390 ms | 24 ms | 84 ms |
| Elasticsearch | 54,466 | 490 ms | 25 ms | 29 ms |
| Kubernetes | 32,126 | 223 ms | 19 ms | 23 ms |
| Gradle | 28,491 | 318 ms | 22 ms | 26 ms |
| VS Code | 21,772 | 165 ms | 18 ms | 25 ms |
| ThingsBoard | 14,264 | 116 ms | 14 ms | 14 ms |
| Keycloak | 13,692 | 111 ms | 13 ms | 16 ms |

Medians on a Mac with redvig 0.14.1 and ripgrep 16.0.0. The picture at the top shows an earlier run with redvig 0.11.1 and other names: 3,518 ms and 31 ms, 113×. [Where each number comes from](benchmarks/NUMBERS.md). An agent with redvig, against the same agent without it:

- **−56% time, −32% input tokens** on six questions such as "who calls this?" (Kilo with Qwen4, redvig 0.11.1). This shows where redvig helps most, and we used these questions to improve it.
- **−9% time** on 18 mixed tasks with renames and edits, our stricter test (Kilo with Inkling 2 Mini, redvig 0.9.1).

[redvig.dev/benchmarks](https://redvig.dev/benchmarks/) has all results, also the losses, and [benchmarks/](benchmarks/) has the code to repeat them.

## Limits

- In Java, `redvig refs Type.name` looks at types: the uses that are surely of that type come first, then those that can be, then those whose type redvig does not know. In the other languages redvig matches names: the answer has the uses of each declaration of that name, with its number only where the code shows it. A compiler or an IDE knows all types.
- Source files over 2 MB are only in the text search.
- In a small repository `grep` does the job without an index.
- Building the index takes time once: with redvig 0.9.1 on 6 cores in Docker, the first `refs` took 4 s in Keycloak and 65 s in Linux.
- `redvig mcp` keeps redvig up to date. If your agent calls redvig only in a shell, run the installer again to update.

## Your own JetBrains IDE

redvig can also connect an agent to the JetBrains IDE that you already run: `redvig ide install`. See [redvig.dev/ide](https://redvig.dev/ide/) and [specs/intellij/plugin.md](specs/intellij/plugin.md).

## Price, pilots, and support

redvig is free for personal use and built on an open-source core. For companies we offer a paid pilot on your own code, tuning, and support: [poc@redvig.dev](mailto:poc@redvig.dev).

We are looking for funding, or directly for tokens, to test redvig with more models and more repositories, and to build shared and public code indexes: [redvig.dev/investors](https://redvig.dev/investors/).

Do you maintain a large public repository, or did an answer look wrong? [Open an issue](https://github.com/jonnyzzz/redvig/issues), so that we can test redvig on your code.

## Privacy

redvig works on your machine and sends us none of your code. Your agent gets the results, and usually sends them to its model provider.

From 0.14, usage statistics are off until you say yes. redvig asks in a terminal at install or on your first search. If you agree, it sends at most one event a week with a random ID, the version, the platform, the number of days with use, and how often each redvig command ran and failed.

Run `redvig telemetry` to check, `redvig telemetry on` to agree, or `redvig telemetry off` to withdraw consent and delete the local ID and counts. Before 0.14, statistics are on by default. To turn them off on any version, set the environment variable `REDVIG_ANALYTICS=0` or `DO_NOT_TRACK=1`, or create the file `~/.redvig/no-telemetry`. Updates have their own switch: `~/.redvig/no-update` or `REDVIG_NO_UPDATE=1`. See the [privacy policy](https://redvig.dev/privacy/) and [specs/cli/telemetry.md](specs/cli/telemetry.md).

## Develop

| Directory | Contents |
|---|---|
| [cli/](cli/) | The `redvig` command, in Rust |
| [intellij/](intellij/) | The IntelliJ plugin |
| [website/](website/) | [redvig.dev](https://redvig.dev/), made with Hugo |
| [benchmarks/](benchmarks/) | The search and agent benchmarks |
| [specs/](specs/) | How each part works, and why |

### Build

Bazel builds the whole repository. You do not need to install it: run the committed wrapper `./bazelw` (`bazelw.cmd` on Windows), which downloads a pinned, checksum-verified [Bazelisk](https://github.com/bazelbuild/bazelisk), which in turn downloads the Bazel version in [.bazelversion](.bazelversion). Nothing else is needed: Hugo is downloaded the same way.

```sh
./bazelw test //...                  # build and test everything
./bazelw build //website:site        # production site in bazel-bin/website/site/
./bazelw run //website:dev           # live-reload preview at http://localhost:1313/
./bazelw run //website:dev -- 8080   # preview on another port
./bazelw build //intellij:plugin     # IntelliJ plugin in bazel-bin/intellij/redvig-intellij.zip
```

Hugo is a pinned, checksum-verified release binary ([tools/hugo/extensions.bzl](tools/hugo/extensions.bzl)), and the layout refuses to render outside Bazel. The first run downloads Bazel and Hugo. Dev mode serves from memory, includes drafts, and rebuilds when files under `website/` change. See [specs/build/bazel.md](specs/build/bazel.md) for how the build is set up.

### GitHub Pages

Pages is set to deploy from **GitHub Actions** with the custom domain `redvig.dev`. To set it up again with `gh`, run:

```sh
gh api -X POST repos/jonnyzzz/redvig/pages -f build_type=workflow
gh api -X PUT repos/jonnyzzz/redvig/pages -f cname=redvig.dev
```

The [deploy workflow](.github/workflows/pages.yml) runs when the website, or the code and the tools that it is built with, change on `main` and can also be run manually. Hugo copies [CNAME](website/static/CNAME) into the artifact. The Pages setting controls the domain for Actions deployments.

Configure the domain's public DNS separately, then enable **Enforce HTTPS** in Pages once GitHub issues the certificate.

### The redvig CLI

The core binary lives in [cli/](cli/) (`redvig`, Rust). A `Cargo.toml` workspace sits next to
the Bazel build so `cargo test` works for developers; Bazel is still the root build. The release
profile (`[profile.release]` in [cli/Cargo.toml](cli/Cargo.toml)) is `lto = "fat"`,
`codegen-units = 1`, `strip = "symbols"`, `opt-level = 3`; CI builds the binary with Bazel's
`--config=release`, which applies the same settings.

[benchmarks/search/](benchmarks/search/README.md) compares its search with ripgrep on large repositories.

#### Test-only seams

Integration tests set `REDVIG_NO_PATH_REGISTRATION` to keep the real user registry out of the
way. It is a test-only seam, not a supported user flag: the install scripts never set it. Without it,
Windows gets `~/.redvig/bin` on the user PATH, and macOS and Linux get a link in a directory of the PATH or a line in the profile.

## License

[Apache License 2.0](LICENSE). See [NOTICE](NOTICE) and [licenses/](licenses/) for the code of others, and [SECURITY.md](SECURITY.md) to report a vulnerability. Built by [Eugene Petrenko](https://jonnyzzz.com/).
