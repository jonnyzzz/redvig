# Search benchmark

`redvig rg` against [ripgrep](https://github.com/BurntSushi/ripgrep) 16.0.0 on four large open-source
repositories at pinned commits. It checks that both give the same output, and measures how long each takes,
how long the index takes to build, and how large it is. [specs/cli/search.md](../../specs/cli/search.md)
describes the index.

## Run it

It needs Python 3 and Git. The clones take about 5 GB.

```sh
./bazelw build //cli:redvig //tools/ripgrep --config=release
python3 benchmarks/search/bench.py --redvig bazel-bin/cli/redvig \
  --rg "$(./bazelw info output_base)/$(./bazelw cquery --output=files //tools/ripgrep)" \
  --repos ~/bench-repos --fetch --out results.json
```

- `--redvig` can also be the binary of a [release](https://github.com/jonnyzzz/redvig/releases). A build
  without `--config=release` is not optimized, and the script refuses it.
- `--repos` is a directory with one clone per repository. `--fetch` gets the missing ones, at depth 1. A clone
  that is there is used as it is, never changed, and must be clean and at the pinned commit.
- `--quick` runs keycloak only, 2 runs of each query.
- The exit code is 1 when any output differs.
- `bench.py --render results.json` writes the tables below. `//benchmarks/search:bench_test` runs the script on a
  tiny repository and checks that the tables match the committed `results.json`.

## How it measures

- **Correctness first.** 43 queries for each repository run with both tools. The exit codes and the sorted lines
  must be equal: ripgrep prints files in no fixed order, redvig sorts them by path. A timed query whose
  output differs gets no time.
- **The same work.** Both get the same arguments and run in the root of the repository. Time is from the start of
  the process until its output was read through a pipe, as an agent does it. Each redvig run is a new process
  that checks the whole tree for changes before it answers.
- **Warm file cache for both.** All files are read once before, and each query runs once with each tool before
  its timed runs.
- **Alternated.** The tools take turns, and each goes first in every second run. The tables show the median, the
  fastest, and the slowest run; `results.json` has all of them.
- **One effect of that order.** A redvig run right after another redvig run is faster than one right after
  ripgrep: 26 against 80 ms for `zzzznotfound` in intellij-community, and 18 against 34 ms in kubernetes. In linux there
  is no difference. The median is between the two.
- **Index.** Built 3 times from nothing with `redvig index`, and 3 times by a first query. That query is
  `-n zzzznotfound`, so compare its time with the first row of the repository's table.
- **Isolated.** Both run with a temporary home directory, which is deleted at the end. Your `~/.redvig` and your
  Git and ripgrep settings play no part.

## Results

The committed run used the macOS binary of release 0.14.1. All four repositories were measured in one run. A download ran
beside the first three, so they were measured again some hours later, and the second times are the committed ones. The
ratios of the two runs differ by up to a quarter, except for the list of files in kubernetes: 1.0 with the download, 2.5 without.

The Mac was on mains power and not idle: an IDE and other programs ran at the same time. The load averages in the table
include the benchmark itself. Read a ratio as a rough size, not as a constant.

What the tables show:

- redvig gains most when the text is rare or absent, and less when most files match.
- A regex without fixed text to look up in the index gains little in keycloak and linux, and takes twice as long as
  ripgrep in kubernetes. In intellij-community it takes a third of the time.
- The first query without an index takes longer than ripgrep takes for the same query, since it builds the index.

linux has 13 pairs of files whose names differ only in case. The file system of this Mac keeps one file of each
pair, so both tools searched 13 files fewer than the commit has.

<!-- results: written by bench.py --render -->

Apple M5 Max, 18 cores, 128 GB, Darwin 27.2.0, 2026-12-30. redvig 0.14.1-g2d9144e08157, ripgrep 16.0.0 (rev 669cb4c755). 6 runs of each query and tool. Times are in milliseconds: the median, and in parentheses the fastest and the slowest run.

| Repository | Files | Size, MB | Queries with equal output | Index size, MB | Index build | First query, without an index | Load average before, after |
|---|--:|--:|--:|--:|--:|--:|--:|
| keycloak | 13,532 | 127 | 43 of 43 | 98 | 209 (207–226) | 212 (204–212) | 6.22, 7.51 |
| kubernetes | 31,819 | 290 | 43 of 43 | 306 | 447 (444–453) | 446 (445–455) | 7.51, 12.7 |
| linux | 98,142 | 1,701 | 43 of 43 | 1,808 | 1,072 (1,013–1,455) | 1,022 (995–1,661) | 12.7, 15.37 |
| intellij-community | 295,422 | 1,090 | 43 of 43 | 1,015 | 6,782 (6,452–6,812) | 6,567 (6,527–6,814) | 16.65, 11.38 |

### keycloak

| Query | Arguments | Lines | ripgrep | redvig | ripgrep / redvig |
|---|---|--:|--:|--:|--:|
| no match | `-n zzzznotfound` | 0 | 140 (134–150) | 15 (11–20) | 9.5 |
| identifier | `-n EXPORT_SYMBOL_GPL` | 0 | 142 (133–142) | 15 (10–19) | 9.4 |
| regex | `-n \bstruct\s+mutex\b` | 0 | 141 (134–142) | 17 (12–21) | 8.5 |
| ignore case | `-n -i deadlock` | 34 | 145 (138–152) | 16 (12–20) | 9.3 |
| common word | `-n TODO` | 360 | 142 (134–145) | 17 (13–21) | 8.5 |
| very common word, file names | `-l return` | 8,093 | 204 (196–206) | 103 (100–108) | 2.0 |
| very common word, lines | `-n return` | 62,287 | 144 (137–146) | 25 (21–29) | 5.8 |
| regex without fixed text | `-n \b[a-z]{3}[0-9]{7}\b` | 0 | 162 (156–167) | 126 (119–130) | 1.3 |
| list of files | `--files` | 13,532 | 38 (35–40) | 13 (12–14) | 2.8 |

### kubernetes

| Query | Arguments | Lines | ripgrep | redvig | ripgrep / redvig |
|---|---|--:|--:|--:|--:|
| no match | `-n zzzznotfound` | 0 | 306 (290–318) | 26 (18–34) | 11.8 |
| identifier | `-n EXPORT_SYMBOL_GPL` | 0 | 301 (284–309) | 25 (18–34) | 11.8 |
| regex | `-n \bstruct\s+mutex\b` | 0 | 296 (284–301) | 33 (27–42) | 9.1 |
| ignore case | `-n -i deadlock` | 287 | 302 (287–306) | 29 (22–38) | 10.3 |
| common word | `-n TODO` | 7,516 | 296 (279–311) | 36 (26–44) | 8.3 |
| very common word, file names | `-l return` | 14,647 | 409 (395–413) | 185 (179–201) | 2.2 |
| very common word, lines | `-n return` | 404,782 | 313 (295–315) | 67 (60–76) | 4.6 |
| regex without fixed text | `-n \b[a-z]{3}[0-9]{7}\b` | 51 | 332 (320–341) | 677 (584–695) | 0.5 |
| list of files | `--files` | 31,819 | 60 (57–62) | 24 (23–26) | 2.5 |

### linux

| Query | Arguments | Lines | ripgrep | redvig | ripgrep / redvig |
|---|---|--:|--:|--:|--:|
| no match | `-n zzzznotfound` | 0 | 702 (679–883) | 23 (22–24) | 30.6 |
| identifier | `-n EXPORT_SYMBOL_GPL` | 21,387 | 682 (678–685) | 35 (34–36) | 19.7 |
| regex | `-n \bstruct\s+mutex\b` | 5,524 | 693 (688–700) | 137 (131–147) | 5.0 |
| ignore case | `-n -i deadlock` | 2,469 | 690 (682–714) | 33 (32–143) | 20.7 |
| common word | `-n TODO` | 6,464 | 684 (679–713) | 36 (35–37) | 18.9 |
| very common word, file names | `-l return` | 48,333 | 1,038 (1,009–1,098) | 575 (563–576) | 1.8 |
| very common word, lines | `-n return` | 1,342,874 | 766 (755–866) | 158 (149–260) | 4.8 |
| regex without fixed text | `-n \b[a-z]{3}[0-9]{7}\b` | 19 | 856 (836–858) | 593 (577–614) | 1.4 |
| list of files | `--files` | 98,142 | 73 (70–77) | 36 (35–38) | 2.0 |

### intellij-community

| Query | Arguments | Lines | ripgrep | redvig | ripgrep / redvig |
|---|---|--:|--:|--:|--:|
| no match | `-n zzzznotfound` | 0 | 4,340 (4,258–4,575) | 51 (25–93) | 85.7 |
| identifier | `-n EXPORT_SYMBOL_GPL` | 0 | 4,135 (3,874–4,366) | 47 (25–72) | 87.4 |
| regex | `-n \bstruct\s+mutex\b` | 0 | 4,159 (3,746–4,303) | 154 (59–279) | 27.0 |
| ignore case | `-n -i deadlock` | 568 | 4,134 (4,108–4,185) | 155 (41–409) | 26.7 |
| common word | `-n TODO` | 8,294 | 4,152 (4,074–4,165) | 156 (65–249) | 26.5 |
| very common word, file names | `-l return` | 89,356 | 4,776 (4,747–4,812) | 1,103 (1,034–1,174) | 4.3 |
| very common word, lines | `-n return` | 706,771 | 4,180 (4,148–4,238) | 308 (173–452) | 13.6 |
| regex without fixed text | `-n \b[a-z]{3}[0-9]{7}\b` | 0 | 4,310 (4,222–4,983) | 1,432 (1,118–1,938) | 3.0 |
| list of files | `--files` | 295,422 | 616 (608–648) | 67 (62–205) | 9.2 |

<!-- end of results -->

## Random names, warm

`warm.py` answers another question: how long does an agent wait for one command when the index is there? It takes names
that the source code declares, from random files with a fixed seed, and compares `redvig rg -nw NAME` with ripgrep and with
the `grep -rnw` of the system, line by line. It also times names that do not exist, `redvig refs`, and `redvig def`.
The slow `grep` ran in three repositories only. Repositories with more than 150,000 files get half of the names.
`warm.json` has the medians of three runs for each name; the table on the homepage shows the median over the names.
`warm-0.11.1.json` is the run of 2026-12-28 behind the 113× at the top of the homepage: [NUMBERS.md](../NUMBERS.md).

```sh
python3 benchmarks/search/warm.py REDVIG RIPGREP warm.json linux=~/bench-repos/linux ...
```

The tools do not take turns here, and other programs ran on the Mac, so small differences mean nothing.

## A new worktree, and the index for code

Two more numbers of the website, with redvig 0.14.1 on the same Mac, 2026-12-30:

- **A new worktree of kubernetes.** With an index of the main clone, `git worktree add`, then `redvig refs GetNamespace` in the
  worktree: 425, 422, 469, and 429 ms. The median of the next five in each: 35, 35, 39, and 37 ms. Each worktree gave
  the answer of the main clone.
- **The index for code of linux.** `redvig index status` counts 5,890,494 declarations and 23,257,969 references. The
  files of that index take 554 MB, next to 1.7 GB for the text.

## Not measured

- A cold file cache, such as the first search after a restart.
- Other machines, file systems, and platforms. These numbers are from one Mac.
- Searches while many files change, and the renewal of an index.
- `redvig mcp`, which keeps the index open between calls, and the other commands, such as `grep` and `find`.
- Memory and processor use.
- Whether an agent works better or faster with it.
