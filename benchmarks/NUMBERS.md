# Where each published number comes from

The numbers on [redvig.dev](https://redvig.dev/), in the [README](../README.md), and on the picture for links. For each: what
was measured, with which version, when, and the file with the raw data.

| Number | What it is | redvig | Measured | Raw data |
|---|---|---|---|---|
| **113×** search | Find a name in intellij-community: 3,518 ms with ripgrep, 31 ms with redvig | redvig 0.11.1 | 2026-12-28 | [warm-0.11.1.json](search/warm-0.11.1.json) |
| Table of 13 repositories | The same, with other names; 139× in intellij-community | redvig 0.14.1 | 2026-12-30 | [warm.json](search/warm.json) |
| **−56% time, −32% input tokens** | Six questions such as "who calls this?" | redvig 0.11.1 | 2026-12-28 | [trials.json](agent/results/trials.json), the fourth trial |
| **−9% time** | 18 mixed tasks with renames and edits | redvig 0.9.1 | from 2026-12-26 | [0.9.1.json](agent/results/0.9.1.json) |
| Claude Code 74 → 45 s, Codex 181 → 132 s | The same six questions, a first look | redvig 0.11.1 | 2026-12-28 | [agents.json](agent/results/agents.json) |
| 43 searches in 4 repositories | `redvig rg` against ripgrep, also where it is slower | redvig 0.14.1 | 2026-12-30 | [results.json](search/results.json) |

## 113×: a name in intellij-community

This is the number at the top of the homepage, on the picture for links, and in posts about redvig.

**The question.** How long does an agent wait for one text search when the index is already there?

- **Repository:** intellij-community at commit `356390830f`, 298,191 files.
- **Commands:** `redvig rg -nw NAME`, and ripgrep 16.0.0 with the same arguments, in the root of the repository. Each run is a
  new process, timed from its start until all its output was read.
- **Names:** six functions and types that the source code declares. A script takes them from random files with a fixed
  seed, so nobody picks those that look good: `checkPreviewAndInvoke`, `KaModuleWithDebugData`, `getPackageName`, `getFamilyName`,
  `RenameFileFix`, `createFileViewProvider`.
- **Warm:** the index is built, and the files are in the memory of the system. A first call of each command is not counted.
- **Same answer:** both tools must print the same lines, or the script stops.
- **Machine:** a Mac with an M5 Max, 18 cores and 128 GB. Other programs ran on it.

Each value is the median of three runs for one name, in milliseconds:

| | 1 | 2 | 3 | 4 | 5 | 6 | Median |
|---|--:|--:|--:|--:|--:|--:|--:|
| ripgrep | 3,527.8 | 3,543.1 | 3,558.0 | 3,508.3 | 3,445.2 | 3,472.4 | **3,518 ms** |
| redvig | 27.2 | 26.3 | 58.1 | 31.2 | 37.1 | 31.2 | **31 ms** |

3,518 / 31 = **113×**.

The same run gave 11× in Linux (580 and 55 ms), 9× in Kubernetes (221 and 24 ms), and 6× in Keycloak (110 and 19 ms), with
12 names each. The gain grows with the repository: ripgrep reads every file, and redvig looks the name up.

## Why the table says 139×

Two days later the same script ran with redvig 0.14.1 in 13 repositories. In intellij-community, at the same commit, it gave
3,612 and 26 ms: 139×. The script now also took names from C++, C#, and TypeScript files, so it had **other names**. Other
programs were running too, so the two runs do not show how much faster 0.14.1 is than 0.11.1. Read both as "more than a hundred times in a repository of this size".

From 2026-12-30 to 2026-12-31 the website showed 139× at the top. We went back to 113×, the number that we had
published before, so that the website, the picture, and the posts say the same. The table keeps the later run.

## What 113× does not say

- It is one text search, not the work of an agent. An agent also waits for its model: see the next section.
- It does not include the build of the index: 6.8 s for intellij-community with redvig 0.14.1, once.
- It holds for rare names. Searches that match most files gain less, and a regex without fixed text can be slower than
  ripgrep: [the 43 searches](search/README.md#results).

## The numbers with an agent

- **−56% time, −32% input tokens.** Kilo with the model Qwen4 35B-A3B answered six questions about Keycloak, Kubernetes, and
  Linux, three times with redvig and three times without: 36 runs. The likely range is 39% to 68% less time, and 9% to
  49% fewer tokens. The trial is small, and we used these questions to improve redvig, so it shows where redvig helps most.
- **−9% time.** Kilo with Inkling 2 Mini did 18 tasks five times each way: 180 runs, with a protocol that was fixed before. The likely
  range is 1% to 22% less. 89 of 90 runs were solved with redvig, and 89 of 90 without. Input tokens showed no clear difference.
- **Claude Code and Codex.** One or two runs for each question: a sign, not a result. Over MCP, Codex gained nothing (203 s).

[agent/README.md](agent/README.md) has the tasks, the checks, and the analysis.

## Measure again

```sh
./bazelw build //cli:redvig //tools/ripgrep --config=release
python3 benchmarks/search/warm.py REDVIG RIPGREP out.json intellij-community=PATH/TO/CLONE
```

To repeat a published run, take the redvig of that [release](https://github.com/jonnyzzz/redvig/releases) and the commit from the raw data.
The names come from what `redvig outline` prints, so another version can pick others. The script that picked the six names of
the 113× is `warm.py` at commit `6cff96e`.

## When a number changes

A number at the top of the homepage, or on the picture, is changed only on purpose, and this file says why. A newer measurement
goes into the table first. `//benchmarks/search:bench_test` compares the website, the picture, and this file with the raw data.
