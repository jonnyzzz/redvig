# Search by the shape of code

`redvig code PATTERN [PATH...]` finds code by its structure, in the languages of [symbols.md](symbols.md), and is an MCP tool
with the same text. `rg` sees lines; this sees that a call can go over three lines, with a comment in it.

```
redvig code 'kmalloc($SIZE, GFP_ATOMIC)'
redvig code -t java 'catch ($E) { }'
redvig code 'if err != nil { return $$$ }' pkg/kubelet
redvig code '$A.equals($A)'
```

Several patterns are answered one after the other, each below a line `pattern: PATTERN`. An argument after the first
pattern is a path when it exists. A lone word, or something with a `/` that does not look like code, is refused: it is a
path with a mistake, or a name for `refs`. `$$$` at an end of the pattern says nothing, and is left out.

| In a pattern | Stands for |
|---|---|
| `$NAME` | one node of the syntax: a name, a call, a block. The same name twice is the same code twice |
| `$_` | one node, each time any |
| `$$$`, `$$$NAME` | any number of nodes beside each other, also none. At the beginning or the end of a pattern it says nothing |
| `\$` | a dollar sign, needed only before a capital letter, `_`, or `$$`: `$name`, `$1`, and `$(` are text of the language |
| white space | any white space, a line break, a comment, or nothing between two tokens |
| the rest | itself |

- A name of a placeholder has capital letters, digits, and `_`.
- White space counts inside of a string: `"a b"` is not `"ab"`; how much there is does not matter.
- **A match is whole.** It is one node, or nodes beside each other. So `$X.close()` is found once in `a.b.close()`, and `1 + $X` is
  not found in `2 * 1 + x`. The `;` at the end of a statement can be left out, and so can a
  comma before a closing bracket, and the lambda behind a call, as in Kotlin: `f($X)` finds `f(1) { }`. A pattern that begins with a name also fits a
  member: `f($X)` finds `a.f(1)`.
- At each place where a match begins there is one match, with the largest code for `$NAME`. Matches can be in each other.
- The answer has the whole lines of the match, as one line and cut after 200 bytes. Several matches in the same lines are shown once.
- `-t LANGUAGE`, `-g GLOB`, and `-l` (only the names of files) are as in `symbols` and `rg`. Files are chosen as by `rg`: in the
  working directory or below PATH, without what is ignored or hidden.
- Exit code: 0, 1 when nothing was found (not an error over MCP), or 2.

## How it works

1. The words of the pattern go to the text index, as in a search with `rg`. Files without one of them are left out.
2. A regular expression made of the pattern looks for its signs and words in their order: only white space may stand between
   those that follow each other, and any text for a placeholder. It is much cheaper than a parser, and a file without that order is
   not parsed. Where a comment begins between two signs, the rest of that text is not compared, so no match is lost.
3. Each file is parsed as for the symbols, with the same limits of size and time. The number of files that pass both checks and could not
   be parsed is in the error output: there may be a match in them.
4. The pattern is **not** parsed, since `catch ($E) { }` or `$X, err := $F()` alone is no program. It is compared with the tokens
   of the file from each token on; the tree says which tokens are a node, and whether the match is whole. So one
   implementation works for every grammar.

`$X = $X` has only one sign that nearly every file has, so it parses nearly every source file. In `drivers/net/wireless` of Linux,
2,224 files with 59 MB, `if (++$X >= $Y) { $X -= $Y; }` took 5.3 s of processor time without the second step and 0.5 s with it, and
`if ($X == $Y) { $X = 0; }` 5.0 and 2.9 s. An agent in a container with few cores waits for all of that.

## Not found

- Code inside of a C macro: the grammar has the body of a `#define` as one text.
- Code of another form that means the same: `if (p == NULL)` for `if (!$P)`.
- `-p PACKAGE`, as `symbols` has it: use a path.

Where the parser cannot read a piece of a file, it has the tokens there without their structure. What is whole is not sure there, so
there can be a match too many or too few.

## Compared with ast-grep

[ast-grep](https://ast-grep.github.io/) 0.51.4 with the same pattern, by file and line of the beginning, on Linux, Kubernetes,
Keycloak, and intellij-community. It parses the pattern, so a call there does not match behind a dot.

| | Pattern | Both | Only redvig | Only ast-grep |
|---|---|---|---|---|
| linux | `kmalloc($SIZE, GFP_ATOMIC)` | 44 | 0 | 0 |
| linux | `kfree($X->$Y)` | 2,600 | 0 | 0 |
| linux | `if (!$P) return -ENOMEM;` | 1,371 | 1 | 0 |
| linux | `memcpy($A, $B, sizeof($C))` | 359 | 86 | 0 |
| kubernetes | `if err != nil { return $$$ }` | 3,180 | 140 | 0 |
| kubernetes | `defer $X.Close()` | 288 | 0 | 0 |
| kubernetes | `$X = append($X, $$$)` | 8,751 | 1,486 | 0 |
| keycloak | `$X.close()` | 1,553 | 0 | 0 |
| keycloak | `new $T($$$)` | 33,711 | 2 | 0 |
| keycloak | `$A.equals($B)` | 5,069 | 0 | 0 |
| keycloak | `assertEquals($A, $B)` | 9,830 | 5,258 | 0 |
| intellij-community | `isinstance($X, $Y)` | 2,370 | 3 | 10 |
| intellij-community | `$X!!.$F($$$)` | 1,156 | 1 | 2 |
| intellij-community | `runBlocking { $$$ }` | 1,579 | 0 | 0 |
| keycloak | `$X.map($F)` | 572 | 0 | 0 |
| intellij-community | `$X.unwrap()` | 5,934 | 1,451 | 0 |

- Only redvig: calls of a member, such as `Assert.assertEquals(...)`, code inside of Rust macros, fields in Go such as `x.y = append(x.y, z)`, and a
  bare `return` for `return $$$`.
- Only ast-grep: ten test files of an IDE with broken code, and two in Kotlin. One has a NUL byte, so it counts as binary; redvig says so. For the
  other, the two name different lines of one match.
