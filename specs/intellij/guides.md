# Guides for agents

`redvig ide guide` prints articles that teach an agent to work with the IDE: what to use the IDE for, and code
to copy for each task. The MCP tool `ide` has the same with `["guide"]` and `["guide", NAME]`. The description of the
tool stays short, because every session pays for it, and points to the guides.

| Command | Output | Exit code |
|---|---|---|
| `ide guide` | The guides by topic, one line each: the name and the summary | 0 |
| `ide guide NAME` | One guide, as Markdown | 0; 2 when there is no such guide |

It needs no IDE and no plugin.

## Files

- One file for each guide: [`cli/redvig/guides/<name>.md`](../../cli/redvig/guides), embedded in the binary.
- `TOPICS` in `cli/redvig/src/ide/guide.rs` has their order. A file that is not in it fails `//cli:guide_test`.
- The first line is the title, `# …`. The next line with text is the summary in the list: one sentence of 20 to 110 characters.
- An HTML comment before the title says where the text comes from. It is not printed.
- A reference to another guide is `` `ide guide NAME` ``, and the test checks that it exists.

## Content

- Few guides, one for each task, that say when *not* to use the IDE: for plain text, redvig's own search
  commands ([search.md](../cli/search.md)) are faster.
- They work on the user's project: understand, check, change, run, test, debug, version control.
- They do not change settings of the IDE, accept agreements, answer first-run dialogs, or choose an SDK. For those they
  tell the agent what to ask the user. `connect` has the list.
- They use the helpers of `ScriptContext`, and the IntelliJ API for the rest.
- An example runs as it is on the project `demo` of `intellij/smoke/guides.sh`. What the reader must replace is a `val` at its
  top. An example that writes prints what it did.
- No claims about speed or quality, and no numbers.

## Fences

| Fence | Meaning |
|---|---|
| `kotlin` | A complete script for `ide run`. It must compile |
| `kotlin skip: REASON` | A script that cannot compile in IntelliJ IDEA, such as one for Rider |
| `sh`, `text` | Commands, and anything else |

A part of a script goes into the text, not into a fence.

## Tests

- `//cli:guide_test` checks the format. It needs no IDE.
- `//cli:guide_examples` prints all examples, wrapped by the code that `ide run` uses. Each gets a package of its own, and
  keeps the line numbers of its article.
- `//intellij:guides_smoke` builds `bazel-bin/intellij/guides-smoke.sh`: the start of the IDE from `smoke.sh`, the checks in
  `guides.sh`, and the examples. It takes the arguments of `smoke.sh`, and in a real IntelliJ IDEA it:
  1. compiles all examples in one run of the IDE's own `kotlinc`, against the classpath of that IDE;
  2. prints how many were compiled and skipped, and the reason for each skip;
  3. runs a part of them as `redvig ide guide` prints them, on a small project with a JUnit test, from a build to a debugger session
     and a rename, and checks the output and the changed files.
