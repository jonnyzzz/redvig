# Agent benchmark

What does redvig change for a coding agent? [Kilo](https://kilo.ai/) with the open-weights model `thinkingmachines/Inkling-2-Mini`, served by
vLLM on our own machine, gets the same tasks on four large open-source repositories, with and without redvig. Programs check the answers against truths
that do not come from redvig. **Status: the protocol is frozen since 2026-12-25. The series on redvig 0.8.1 is done:
180 runs, no proven difference over all tasks. The same series on redvig 0.9.1 is done too: 180 runs, 9% less time (likely
range 1% to 22% less), as many tasks solved, no proven difference in input tokens.**

## Conditions

| | Tools of the agent |
|---|---|
| A | Kilo's own tools and the shell, with ripgrep, Git, and the compilers installed |
| B | The same, and redvig as an MCP server |

- All else is identical: the image, the model and its settings, the prompt, the commit, the limits, the machine.
- The prompt never mentions redvig. In B the agent sees what any MCP client gets from the server: the tools with their
  descriptions, and a short text on which question goes to which tool. They make each request longer: that cost is part of
  the result.
- **What a pilot changed.** One run of each task with redvig 0.5.1 had shown that the agent hardly called the symbol tools:
  the server did not say when they help. redvig 0.7 sends that text and has shorter descriptions. They were written from
  what the tools do, but their author knew these tasks. A second pilot, with 0.7.1, showed that calls of `grep` on a
  directory failed without `-r`; in 0.8 they search it. The runs of the pilots are in no result.
- **What the series on 0.8.1 changed.** In many runs with redvig the agent never called it, or searched again after it. redvig 0.9
  lists 8 tools instead of 17, has a new text on when to use them, and names the function around each use. These changes were
  tried on six other tasks, never on the 18 of the benchmark. Their author had read the transcripts of the 18, though.
- redvig neither updates itself nor sends usage statistics in the containers.
- In B, the text index and the symbol index are complete before the run starts. The harness checks it with `redvig index
  status`, and does not start without it. The time to build them is measured apart, under the same limits.

## Tasks

`tasks/<id>/` has the prompt, the truth, and, for a change, the check.

| Task | Repository | Kind | Language | Expected items |
|---|---|---|---|--:|
| `linux-sysfs` | linux | what is behind a file in `/sys`, through macros | C | 2 |
| `linux-callers` | linux | all calls of a function, also in macros | C | 23 |
| `linux-msleep` | linux | a shape of code: short sleeps | C | 37 |
| `linux-rename` | linux | rename a macro, also in documentation | C | |
| `keycloak-actions` | keycloak | all implementations of an interface | Java | 19 |
| `keycloak-callers` | keycloak | all calls of a method, with a namesake | Java | 21 |
| `keycloak-dialogs` | keycloak | a shape of code: an option that is not set | TypeScript | 26 |
| `keycloak-weeks` | keycloak | a small change with a test | Java | |
| `kube-importers` | kubernetes | who imports a package | Go | 27 |
| `kube-callers` | kubernetes | all calls of a method, with a namesake | Go | 12 |
| `kube-eof` | kubernetes | a shape of code: direct comparisons with `io.EOF` | Go | 19 |
| `kube-age` | kubernetes | a small change with a test | Go | |
| `kube-rename` | kubernetes | rename a method, but not its namesake | Go | |
| `idea-overloads` | intellij-community | which declaration a call means | Kotlin | 4 |
| `idea-widgets` | intellij-community | all implementations of an interface | Kotlin, Java | 40 |
| `idea-notification` | intellij-community | from a text on the screen to the code | text, Java | 4 |
| `idea-catching` | intellij-community | a shape of code over many lines | Kotlin | 22 |
| `idea-rename` | intellij-community | rename a function used from two languages | Kotlin, Java | |

The tasks are questions that a developer asks. They were not chosen by whether redvig wins:

- `idea-notification`, `linux-msleep`, and `keycloak-weeks` need a text search or an edit; symbols should not help there.
- `linux-sysfs` and `linux-callers` depend on C macros, where [redvig's symbols](../../specs/cli/symbols.md#not-found) are
  known to be weak.

### Truths

`tasks/<id>/task.json` names the source of each truth: javac, `go/parser`, `go/types`, the parsers of the Kotlin and
TypeScript compilers (`truth/`), a hidden test, or a list of all lines with a word, each of them read. redvig is never a source,
and the agent's own claim plays no part.

- **Missed** and **extra** items are counted apart. **Solved** means none of both, and for a question also that the repository
  was not changed.
- A rename is compared with the expected tree: without white space, and in Go token by token without comments.
- A small change is tested by a hidden test in a fresh container. `kube-age` also runs the tests that the agent left.
- `agentbench.py verify` shows that each check accepts the truth and refuses an empty answer.

## Method

- **A fresh container for each run**, with 6 cores and 4 GB, on Linux arm64. No path of the host is mounted. The files of the
  repository are read once before the start, in both conditions, so that the file cache is warm.
- **No network** but the chat completions of the model server, through a small proxy. The agent cannot look up an answer, and
  neither Kilo nor redvig can update itself. The proxy asks for each answer in one piece, because streams stood still on our
  network. This was changed after the protocol was frozen, before any run of the series counted. The version of redvig is read before and after each run.
- **Limits:** 30 minutes, 100 turns. A run that reaches the time limit is a failure and stays in the data.
- **Order:** each round has all tasks in both conditions once, shuffled with a fixed seed. One run at a time.
- **Kilo's configuration** (`images/kilo.json`) turns off updates, telemetry, sharing, and snapshots of the working tree. The model
  has the settings of its server; Kilo sends no temperature.
- **Someone else on the server?** Its request counter must grow by exactly the requests of the run. Otherwise the run is
  marked as disturbed, kept in `attempts/`, and done again. The same holds when the harness or the server fails,
  when an answer of the server breaks off or takes 10 seconds more than its tokens need at 20 a second, when a request never gets an answer, and when the computer slept during the run. Nothing else
  is ever done again or left out.
- **Tokens** are those that the server reports for each request. Cached input tokens are the growth of the server's counter
  of prefix cache hits.
- **Time** is from the start of Kilo to its end. Other work runs on the machine, so times have noise that tokens and turns do
  not have. The load is recorded with each run.

## Analysis plan

Written before the measured runs. Runs of the pilot are not used.

1. For each task and condition: the number of solved runs, and the median, the smallest, and the largest value of missed and
   extra items, seconds, turns, input tokens, input tokens that were not cached, and output tokens. All runs count, solved or not.
2. A difference for one task is called one only when the exact two-sided Mann-Whitney test gives p < 0.01. Otherwise it is
   called noise.
3. Over all tasks: the geometric mean of the ratios of the medians, B to A, for time and tokens, with a 95% interval from
   10,000 bootstrap samples of the runs within each task and condition. For the solved rate, the difference and a permutation
   test within the tasks. An interval that contains 1 is called noise.
4. The same by repository, without a claim about significance.
5. For each task where B is worse or equal, the transcripts are read, and the reason is written down.
6. The website shows four tasks that were chosen before the series: `linux-callers`, `keycloak-actions`, `kube-rename`, and
   `idea-notification`. They stay, whatever their result is.

## Run it

It needs Docker on an arm64 machine, Python 3, and an OpenAI-compatible model server (vLLM, for its counters).

```sh
export AGENTBENCH_ENV=~/agentbench.env   # AGENTBENCH_MODEL_URL, _MODEL_ID, _SECRETS, _OUT
python3 benchmarks/agent/agentbench.py build --repos ~/work --redvig-dir ~/Downloads
python3 benchmarks/agent/agentbench.py verify
python3 benchmarks/agent/agentbench.py run --series first
python3 benchmarks/agent/agentbench.py report --series first
```

- `config.json` pins everything: the base image, Go, ripgrep, Kilo, redvig with its SHA-256, the commits, and the limits.
- `--repos` has a clone of each repository. The images take the pinned commit from it and nothing else.
- `run` continues after an interruption with the runs that are missing. It refuses to start with changes that are not
  committed, unless it is a `--pilot`.
- `secrets` fails when a word of `AGENTBENCH_SECRETS` is in a file that Git tracks or in a commit of the branch; `run` starts
  with it, and looks for the same words in the output of each run.

## Results

[redvig.dev/benchmarks](https://redvig.dev/benchmarks/) shows them. Here are the numbers behind it:

- `results/0.8.1.json` and `results/0.9.1.json`: every run of the two series, without its transcript.
- `results/trials.json`: every run of the four trials, with their questions. The fourth ran with redvig 0.11.1 and the model
  `Qwen/Qwen4-35B-A3B-FP8`, the others with test builds, 0.9.1, and Inkling. These trials have no truth: their
  answers were compared with each other. They used the harness of this directory with other images and questions.
- `results/agents.json`: a first look at Claude Code and Codex with redvig 0.11.1, six questions, one or two runs each. It is no benchmark.
- `results/descriptions.json`: nine questions that describe a function in words, with 0.11.1, a test build, and without redvig, on Qwen4.
- `results/index.json`: three builds of each index.
- `export.py` makes the first file from a series, and `website/data/agent_benchmark.json` from all of them. A test fails when
  the website does not match the runs.

## Limits of the result

- One model, one agent, one version of each. It says little about others.
- Four repositories and 18 tasks. Five runs show large differences, not small ones.
- Condition A has no language server. An agent with one is another comparison.
- The model may know these repositories from its training. That is the same in both conditions.
