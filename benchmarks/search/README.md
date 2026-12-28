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
  ripgrep, in most rows for keycloak, kubernetes, and linux: 42 against 75 ms for `zzzznotfound` in linux.
  The median is between the two.
- **Index.** Built 3 times from nothing with `redvig index`, and 3 times by a first query. That query is
  `-n zzzznotfound`, so compare its time with the first row of the repository's table.
- **Isolated.** Both run with a temporary home directory, which is deleted at the end. Your `~/.redvig` and your
  Git and ripgrep settings play no part.

## Results

The committed run used the macOS binary of release 0.3.1 and took 12 minutes, 9 of them for intellij-community.

The Mac was on mains power and not idle: other builds and a virtual machine ran at the same time. Sampled every 20
seconds, they used 1 to 8 of the 18 cores, about 3 in the median. The load averages in the table include the
benchmark itself.

Three earlier complete runs, with release 0.2.1, on battery and with more other work, are not shown because they
were disturbed: half of the median times were over 1.4 times as long, and one was 5 times as long. All output was
equal in them too. The ratios also moved, for `zzzznotfound` in intellij-community from 4.5 to 6.0. Read a ratio as
a rough size, not as a constant.

What the tables show:

- redvig gains most when the text is rare or absent, and less when most files match.
- A regex without fixed text to look up in the index gains little in keycloak and linux, and is slower than ripgrep
  in kubernetes. In intellij-community it takes half the time.
- Listing files is slower than ripgrep in intellij-community.
- The first query without an index takes longer than ripgrep takes for the same query, since it builds the index.

linux has 13 pairs of files whose names differ only in case. The file system of this Mac keeps one file of each
pair, so both tools searched 13 files fewer than the commit has.

<!-- results: written by bench.py --render -->

Apple M5 Max, 18 cores, 128 GB, Darwin 27.2.0, 2026-12-24. redvig 0.3.1-g17350f037d85, ripgrep 16.0.0 (rev 669cb4c755). 6 runs of each query and tool. Times are in milliseconds: the median, and in parentheses the fastest and the slowest run.

| Repository | Files | Size, MB | Queries with equal output | Index size, MB | Index build | First query, without an index | Load average before, after |
|---|--:|--:|--:|--:|--:|--:|--:|
| keycloak | 13,532 | 127 | 43 of 43 | 98 | 239 (238–264) | 235 (233–298) | 6.35, 8.82 |
| kubernetes | 31,819 | 290 | 43 of 43 | 306 | 397 (396–399) | 398 (396–400) | 8.82, 12.01 |
| linux | 98,142 | 1,701 | 43 of 43 | 1,808 | 883 (863–915) | 897 (896–900) | 12.01, 25.46 |
| intellij-community | 295,422 | 1,090 | 43 of 43 | 1,015 | 7,221 (6,409–7,242) | 6,927 (6,862–7,042) | 25.46, 16.22 |

### keycloak

| Query | Arguments | Lines | ripgrep | redvig | ripgrep / redvig |
|---|---|--:|--:|--:|--:|
| no match | `-n zzzznotfound` | 0 | 126 (117–129) | 16 (13–20) | 8.0 |
| identifier | `-n EXPORT_SYMBOL_GPL` | 0 | 127 (120–129) | 16 (12–20) | 8.0 |
| regex | `-n \bstruct\s+mutex\b` | 0 | 126 (117–132) | 18 (14–22) | 7.1 |
| ignore case | `-n -i deadlock` | 34 | 126 (118–129) | 16 (13–20) | 7.7 |
| common word | `-n TODO` | 360 | 126 (118–128) | 18 (14–21) | 7.1 |
| very common word, file names | `-l return` | 8,093 | 180 (171–183) | 105 (101–109) | 1.7 |
| very common word, lines | `-n return` | 62,287 | 127 (120–131) | 27 (23–30) | 4.8 |
| regex without fixed text | `-n \b[a-z]{3}[0-9]{7}\b` | 0 | 140 (134–141) | 130 (125–138) | 1.1 |
| list of files | `--files` | 13,532 | 35 (32–36) | 15 (14–15) | 2.4 |

### kubernetes

| Query | Arguments | Lines | ripgrep | redvig | ripgrep / redvig |
|---|---|--:|--:|--:|--:|
| no match | `-n zzzznotfound` | 0 | 253 (242–257) | 26 (19–33) | 9.8 |
| identifier | `-n EXPORT_SYMBOL_GPL` | 0 | 248 (236–252) | 26 (19–34) | 9.6 |
| regex | `-n \bstruct\s+mutex\b` | 0 | 251 (238–253) | 36 (29–44) | 7.0 |
| ignore case | `-n -i deadlock` | 287 | 251 (239–253) | 30 (23–37) | 8.3 |
| common word | `-n TODO` | 7,516 | 249 (235–255) | 37 (29–44) | 6.8 |
| very common word, file names | `-l return` | 14,647 | 340 (324–342) | 183 (174–189) | 1.9 |
| very common word, lines | `-n return` | 404,782 | 258 (247–263) | 71 (63–77) | 3.7 |
| regex without fixed text | `-n \b[a-z]{3}[0-9]{7}\b` | 51 | 275 (263–280) | 606 (579–630) | 0.5 |
| list of files | `--files` | 31,819 | 52 (50–53) | 24 (23–28) | 2.1 |

### linux

| Query | Arguments | Lines | ripgrep | redvig | ripgrep / redvig |
|---|---|--:|--:|--:|--:|
| no match | `-n zzzznotfound` | 0 | 612 (589–618) | 58 (42–75) | 10.5 |
| identifier | `-n EXPORT_SYMBOL_GPL` | 21,387 | 612 (587–629) | 75 (54–89) | 8.2 |
| regex | `-n \bstruct\s+mutex\b` | 5,524 | 624 (595–628) | 172 (138–186) | 3.6 |
| ignore case | `-n -i deadlock` | 2,469 | 619 (598–631) | 69 (51–90) | 9.0 |
| common word | `-n TODO` | 6,464 | 643 (609–652) | 83 (56–89) | 7.8 |
| very common word, file names | `-l return` | 48,333 | 994 (948–1,079) | 705 (597–765) | 1.4 |
| very common word, lines | `-n return` | 1,342,874 | 640 (613–704) | 204 (167–222) | 3.1 |
| regex without fixed text | `-n \b[a-z]{3}[0-9]{7}\b` | 19 | 761 (740–770) | 615 (596–685) | 1.2 |
| list of files | `--files` | 98,142 | 68 (67–69) | 53 (52–55) | 1.3 |

### intellij-community

| Query | Arguments | Lines | ripgrep | redvig | ripgrep / redvig |
|---|---|--:|--:|--:|--:|
| no match | `-n zzzznotfound` | 0 | 4,129 (4,093–4,197) | 804 (719–866) | 5.1 |
| identifier | `-n EXPORT_SYMBOL_GPL` | 0 | 4,183 (4,114–4,247) | 769 (708–832) | 5.4 |
| regex | `-n \bstruct\s+mutex\b` | 0 | 4,065 (4,034–4,133) | 903 (782–1,060) | 4.5 |
| ignore case | `-n -i deadlock` | 568 | 4,089 (4,031–4,104) | 877 (750–932) | 4.7 |
| common word | `-n TODO` | 8,294 | 4,032 (3,899–4,127) | 899 (777–1,005) | 4.5 |
| very common word, file names | `-l return` | 89,356 | 4,596 (4,491–4,659) | 1,836 (1,763–1,950) | 2.5 |
| very common word, lines | `-n return` | 706,771 | 4,109 (4,064–4,154) | 1,043 (849–1,245) | 3.9 |
| regex without fixed text | `-n \b[a-z]{3}[0-9]{7}\b` | 0 | 4,220 (4,074–4,245) | 2,063 (1,929–2,238) | 2.0 |
| list of files | `--files` | 295,422 | 580 (536–722) | 881 (815–969) | 0.7 |

<!-- end of results -->

## Random names, warm

`warm.py` answers another question: how long does an agent wait for one command when the index is there? It takes names
that the source code declares, from random files with a fixed seed, and compares `redvig rg -nw NAME` with ripgrep and with
the `grep -rnw` of the system, line by line. It also times names that do not exist, `redvig refs`, and `redvig def`.
The slow `grep` ran in three repositories only. Repositories with more than 150,000 files get half of the names.
`warm.json` has the medians of three runs for each name; the table on the homepage shows the median over the names.

```sh
python3 benchmarks/search/warm.py REDVIG RIPGREP warm.json linux=~/bench-repos/linux ...
```

The tools do not take turns here, and other programs ran on the Mac, so small differences mean nothing.

## Not measured

- A cold file cache, such as the first search after a restart.
- Other machines, file systems, and platforms. These numbers are from one Mac.
- Searches while many files change, and the renewal of an index.
- `redvig mcp`, which keeps the index open between calls, and the other commands, such as `grep` and `find`.
- Memory and processor use.
- Whether an agent works better or faster with it.
