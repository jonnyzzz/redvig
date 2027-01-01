# Search and viewing commands

An agent in a large repository spends most of its calls on finding and reading code. redvig gives it the
commands it already knows. `rg`, `grep`, and `find` are answered from an index, which `index` shows. `ls`, `cat`, `head`,
`tail`, `sed`, and `wc` read the directory or the file itself.

## Rules

1. **One implementation.** The CLI (`redvig rg -n foo src`) and the MCP tools (`rg` with
   `{"args": ["-n", "foo", "src"], "cwd": "/repo"}`) run the same function and give the same text.
2. **The index never changes an answer.** With it, without it (`REDVIG_NO_INDEX=1`), and right after any
   change on the disk, the output is the same. Only the time differs.
3. **An option that is not supported is an error**, exit code 2. It is never ignored: a different answer
   than the one asked for is worse than none.
4. **Commands only read.** There is no `sed -i`, no `find -delete`, and no `find -exec`.
5. **The order is fixed:** results are sorted by path.

`redvig COMMAND --help` lists the options. The MCP descriptions are shorter (§ MCP).

## Differences from the original tools

| Command | Difference |
|---|---|
| `rg` | Without a path it searches the working directory, never the standard input; `-` is the standard input. `-g` and `-t` only narrow the search: in ripgrep, `-g '*.log'` also brings back ignored files. `.git` is searched only with `-uu`. No PCRE2, `-L`, `-z`, or `--sort` other than by path. |
| `grep -r`, `find` | Skip what `.gitignore` leaves out, and `.git`; `--no-ignore` includes both. A path that is named is always searched. |
| `grep` | `-r` skips binary files. `-P` is Rust regex syntax. A backreference or a look-around is an error. |
| `find` | Tests only. `-size` and times are read from the disk. |
| `ls -l` | Type, permissions, size, UTC time, and name. No owner. |
| `sed` | The commands `p`, `d`, and `q`, with addresses. |

`rg` and `grep` use ripgrep's libraries for matching, printing, and ignore rules.

`rg --include GLOB` is `rg -g GLOB`, and `--exclude GLOB` is `-g '!GLOB'`. Both take a space or `=` and can be
repeated. The order is the order of the globs. `rg -rn` replaces a match with `n`, as in ripgrep.

## MCP

- **What the agent reads is short**, because a client sends it to the model with each request: a description says when to use
  the tool, the arguments that matter most, and the limits of the answer. `["--help"]` prints the rest. `initialize` has
  `instructions`: which question goes to which tool. A test limits the size of both. The texts are in
  `cli/redvig/src/tools/brief.rs`.
- **The list has only what a shell does not have as well**: `rg`, `outline`, `symbols`, `def`, `refs`, `package`, `code`, and `ide`. A
  client sends the list with each request: with all 17 tools it was about 4,000 tokens. The other commands (`grep`, `find`, `ls`, `cat`, `head`, `tail`, `sed`, `wc`, `index`) are for the command
  line. `tools/call` still runs them, for a client that has their names from an earlier version.
- Every tool takes `args`, a list of strings without shell quoting, and `cwd`, an absolute directory.
- The result is stdout followed by stderr, at most 60,000 bytes together. What is cut is cut on a line, and the
  result says so. Of many errors, the first and the last ones stay.
- `ide` is not marked read-only.
- `isError` is set when the command failed. A search without a match is not an error.
- There is no standard input: `cat` without a file is an error. `grep` without a file, or with a directory, works as with
  `-r`: agents forget it, and an error only sends them back to the shell.

## Index

One index per Git repository or worktree, in `~/.redvig/index/<name>-<hash of the path>/`, for its owner only
(mode 0700), because it holds the sources. A tree without `.git` is read from the disk.

- **Shards** (`*.shard`): up to about 16 MB of file contents each, in path order, with the trigrams of each
  chunk. A chunk is a run of whole files of about 64 KB. A shard is written once and never changed.
- **Manifest** (`*.manifest`): all directories and files with size, times, and inode, and the place of the
  contents. `current` names the manifest in use.

- **A new worktree** starts from the index of another worktree of the same repository, the one renewed last: a shard
  whose files have the same paths and bytes is linked, with its symbols, instead of written. The bytes are compared,
  so a wrong guess costs time and never an answer.
- **A renewed shard** keeps the older table of symbols beside it (`*.base`), with a list of the files that are the same
  (`*.same`), until the first query for symbols: it copies those and parses only the others.
- **Symbols** (`*.symbols`), next to a shard, only after a command asked for them: [symbols.md](symbols.md).

All are memory-mapped: a one-shot command reads only the pages that it needs, and processes share them.
Source files are never mapped, because others change them.

**A query** turns the regex into trigrams that every match must contain, takes the chunks that have them, and
runs the real regex on those. A regex without such trigrams, an inverted match, or a list of files without a
match reads everything.

**Fresh answers.** Each command first compares the recorded state of every directory and file with the disk.
A text search or a listing in one directory compares only that directory, with all below it, and the ignore files above it.
What differs is read from the disk. A file that was written in the same clock tick as it was indexed counts as
changed, since its time stamps prove nothing. Over 256 changed files or directories, over 16 MB of changes, or a
changed ignore file, also one that is itself ignored, renews the index; unchanged shards are kept. A lock file lets
one process do that at a time.
The files of the old index are deleted then; on Windows, where a mapped file cannot be deleted, at the next
renewal after no process has them open.

**Large repositories on macOS.** To compare 98,000 files with the disk (Linux) takes 30 ms more than to ask what
changed. And macOS keeps the state of 263,168 files in memory. Beyond that, asking for the state of each file takes ten
times as long. So with 50,000 files or more, the change journal of macOS (FSEvents) names what to compare. The journal
is some milliseconds behind the disk: each command makes a small file next to the index, and waits until the journal has
it. When the journal lost events, does not answer in time, or is on another volume, the command compares everything. It
also does so 10 minutes after the last time. In time means 50 ms up to 150,000 files, where comparing takes no longer
than a slow answer, and 0.8 seconds above. A query that reads from a mark renews it after 2,000 events of the system:
from a mark of some minutes ago the journal needs 0.1 to 0.3 seconds. `REDVIG_JOURNAL=0` turns the journal off.

The journal reports a file that has, or once had, a second name (a hard link) under either of them. When that name is outside
of the repository, nothing is reported here, not even that the file was deleted. So an answer checks each file that it is
about to show: one that is gone or differs is read from the disk, or the question is answered again after a whole comparison,
and the next command compares everything. A command that only lists names compares all directories, since a directory that
lost an entry has another time: 23 ms more in intellij-community, 3 ms in Linux. `cli/tests/random_edits.py` compares the
answers after random edits.

Known limits of the journal, for at most these 10 minutes: what a program wrote to a file that it still holds open is seen when it
closes the file. And when a file with such a second name was changed, and only its new text matches, the match can be missed.

Only regular files are read: a pipe, a socket, or a device is listed by `find`, and never opened. One that is named as
an argument of `rg` or `grep` is read, as in ripgrep.

The index changes one thing in an answer: the summary of `--json` counts the files and bytes that were searched, and the
index leaves out files that cannot match.

Known limit: an ignore file that is a pipe, such as `.gitignore` or `.git/info/exclude`, is opened, as in ripgrep, and the command waits for its writer.

Known limit: an edit that keeps the size and restores all time stamps is not seen. On Windows, where the
creation time stands in for the change time, that is an edit that keeps the size and the modification time.

**Size.** The index is about as large as the text of the repository. `redvig index clear` deletes it, after a
build that runs has ended; the lock file stays. The index
of a repository that no longer exists is deleted when the next new index is built. A damaged index is built
again. When an index cannot be written, commands read the disk.

Files over 64 MB are not stored; they are read when searched. A binary file is stored up to its first NUL byte,
which is where ripgrep stops too.

## Tests

`//cli:search_test` runs the real binary: `rg` against the pinned ripgrep (`//tools/ripgrep`) with and without
the index; `grep`, `find`, `sed`, and the others against the system's own on macOS and Linux; the answers after
each kind of change on the disk; a damaged index; parallel processes; and the MCP tools against the CLI.

[The search benchmark](../../benchmarks/search/README.md) compares output and time with ripgrep on four large
repositories. It is run by hand; its results are in the repository.
