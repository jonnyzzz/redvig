# Symbols

`rg` finds text. An agent also asks: what does this file declare, where is this name declared, who uses it, and
what is in this package. Five commands answer that from the syntax, for Java, C, Go, Python, JavaScript, TypeScript,
Rust, C++, Kotlin, and C#. `-t` takes the names of `rg -t` too: `ts` is `.ts` and `.tsx`, and `js` is `.js` and `.jsx`.

| Command | Answer |
|---|---|
| `outline FILE[:LINE,...]...` | The package and the declarations of files, nested, with their lines. With lines, only the declarations around them. With more than 100 in all, those that have nothing inside are printed as lines and name, several to a line; `--full` prints all signatures. No declaration is left out. Several files are each under their name; one that cannot be read does not hide the others, and the exit code is 2 |
| `symbols [-in] [-k KIND] [-p PACKAGE] [-t LANGUAGE] PATTERN [PATH...]` | Declarations whose name matches |
| `def [-g GLOB] NAME... \| FILE:LINE:COL \| FILE:LINE [PATH...]` | Where a name is declared, the best candidate first |
| `refs [-n] [-l] [-k KIND] [-g GLOB] [--no-tests] [-p PACKAGE] [-t LANGUAGE] NAME... \| FILE:LINE:COL \| FILE:LINE [PATH...]` | Uses of a name, or of all names that match a pattern, with the declaration around each, and its lines when it has several |
| `package [-t LANGUAGE] [NAME [DIR]]` | All packages, those that match a pattern, or the files of one and what they import |

The [rules of the search commands](search.md#rules) hold here too: the CLI and the MCP tools give the same
text, the index never changes an answer, an unknown option is an error, and the order is fixed. The exit code is
0, 1 when nothing was found (not an error over MCP), or 2.

With several names, `def` and `refs` answer each in order. An existing file or directory after the first name
limits all the answers. Any other argument with a `/` or `*` is an error, not a name. Exit code 0 means at least one name gave a result. `symbols` and `refs` always show line
numbers, so `-n` changes nothing. In `symbols`, use `-k interface` for the kind and `-t java` for the language.

## What an answer means

tree-sitter knows the syntax and no types. So:

- **A candidate is never shown as the answer.** `def` says how many candidates there are, and why each one is
  one. `refs` counts uses of a *name*, and says how many declarations have it.
- Exact answers need the model of an IDE: [`redvig ide`](../intellij/plugin.md).

From a place in a file, `def` sorts by this reason:

| Reason | Java, Kotlin, C# | C, C++ | Go | Python, JavaScript, TypeScript, Rust |
|---|---|---|---|---|
| `[same file]` | the file itself | the file itself | the file itself | the file itself |
| `[imported]` | the class is imported by name, or it is a member of such a class | the header is included, or it is the definition of what an included header declares | the directory is imported | the file is imported |
| `[same package]` | the same package | the same directory | the same directory | the same directory |
| `[wildcard import]` | `import a.b.*` | | | |
| `[elsewhere]` | | also a header that another header includes | | also what an imported file passes on |
| `[private there]` | `private` in another file | `static` in another `.c` file | a small first letter, in another directory | |

- Candidates are of the language of the place. JavaScript and TypeScript use each other, and so do C and C++, and
  Java and Kotlin. In C#, `[same package]` is also a namespace around that of the file. A Java `import static a.ShopKt.close` leads to the function `close` of the Kotlin package `a`.

- A place on a parameter or a local variable gives that variable, and the line where its scope ends.
- For a call, only what can be called is shown, and for a type only types, unless no declaration of the name fits.
  In C, `a->f` is a field, and `f` alone is none. In C++, `a.f` is a field or a method.
- A Go import is the package with this import path, see [below](#packages). In Kubernetes each of the 75,825 imports
  of a package that is in the repository leads to its directory and to no other, and none of the 39,953 imports of the
  standard library leads to one. `replace` in a `go.mod` is not read. Without a `go.mod`, the end of a path counts,
  as in the next point.
- A Rust `use` is compared with the names of modules: `crate`, `self`, and `super` from the module of the place, and
  others from a module below it or a crate. What a crate passes on with `pub use`, and dependencies that `Cargo.toml`
  renames, are `[elsewhere]`. In intellij-community, the 1,237 modules are named as Cargo names them, and 299 of 300
  imported names lead to the right file alone.
- An `#include`, and an import of the others that is not relative match the end of a path, since the setup of
  the build is not known: `tsconfig.json` and the path of Python are not read.
  - Python: `a.b` is `a/b.py` or `a/b/__init__.py` in any directory. `import a` is only beside the file, at the root of the
    repository, or in a `src`.
  - JavaScript and TypeScript: a name such as `react` or `@scope/name` is the package whose `package.json` has it, and each file in it is
    `[imported]`: the list of what a package exports names built files. `@scope/name/lib/shop` is `src/shop.ts` there. The paths
    that `tsconfig.json` defines are not read. In Keycloak, 299 of 300 names that are imported from a package of the
    repository lead only to files that declare them for export. `./shop.js` is also `shop.ts`. In Keycloak, 399 of 400
    names that are imported by a relative path lead to the right file alone, and one also to a second imported file.
- At most 20 candidates are shown for a place; the first line has the full number.

## What an import says

`def FILE:LINE:COL` first reads what the imports of the file say about the name:

- `import { real as nick }` leads from `nick` to the declarations of `real`, and the first line says so. The same in Python and Rust.
- The name before it decides in `labels.Set`, `store.open`, and `daemon::make`, where that name is an import.
- A declaration in the module that the import names comes first. Any other one is never `[imported]`.
- When no declaration is found there, the first line says `no declaration of Status found in crate::report, which is imported
  here`, and what follows are others by that name. This happens with what a macro declares, and with a library that is not in the
  repository.

In C++, a name has its namespaces, also in a definition outside of its class: `acme.shop.Till.ring`. `def` takes `::` and `.`.

## Packages

`package NAME DIR` counts only the files below DIR and shows only their imports.

`package NAME` and `-p PACKAGE` take each name that a package has:

| Language | Names |
|---|---|
| Java, Kotlin, C# | the declared one: in C#, the namespace |
| Go | the import path, from the nearest `go.mod` above the file or below `vendor`; the directory; the declared name |
| Python | the dotted name `a.b`, from the chain of directories with an `__init__.py`; the directory |
| Rust | the module `tokio::sync::mutex`: the crate from the nearest `Cargo.toml`, the rest from the path; the directory |
| JavaScript, TypeScript | `@scope/name/src/shop`: the name in the nearest `package.json` that has one, and the directory below it; the directory |
| C, C++ | the directory |

- `package NAME` looks for a directory, an import path, or a dotted name first. Only when there is none is it the declared
  name of Go. When several packages declare it, as with `package v1`, they are listed. When NAME has no files itself, the
  packages below it are listed.
- Tests in `package shop_test` are a package of their own, `example.org/shop_test`. The directory has both.
- `outline` reads the file, and takes its declarations from the index when that has the same contents, byte for byte.
  Nothing else is compared with the disk, so it is as fast in any repository. An edited file, one that the index does
  not have, and `FILE:LINE` are parsed: 7 to 140 ms, most of it to compile the query of the language.
- `outline` begins with the package: `package scheduler (k8s.io/kubernetes/pkg/scheduler)`. It has no such line where
  the directory is the only name.
- A Rust file is a module of its own. The crate is the name in `[lib]`, or else in `[package]`, with `_` for `-`. Each file in
  `src/bin`, `tests`, `examples`, and `benches` is a crate. Where `[lib]` has another path than `src/lib.rs`, and for files
  outside of these directories, only the directory is known. An inline `mod x { }` is a declaration, and no package.
- The index has only what the file itself says. `go.mod`, `Cargo.toml`, `package.json`, and `__init__.py` are read from the disk by each query that
  needs them, so an edit of one counts at once.

## Patterns

`symbols` takes a pattern; `refs` and `package` take one with an option for its form. The form is never guessed.

| Option | Form | Matches |
|---|---|---|
| `-e`, the default of `symbols` | a regex, as for `rg` | a part of the name; with `--qualified` (`symbols` only), of the qualified name |
| `--glob` | `*` and `?` in one part of a name, `**` over dots | the whole name; with a dot in the glob, the whole qualified name. `a.**.B` is also `a.B` |
| `--camel` (`symbols`, `refs`) | the beginnings of words | from the start of the name: `UsProv` is `UserProvider` and `UserStorageProvider`, `wUP` is `wake_up_process`. A capital begins a word; other letters match in either case |

In `refs` and `def`, `-g GLOB` is a filter for files, as in `rg`: relative to the working directory, repeatable, and with
`!` it leaves files out. `--glob` after the name is the same, since agents write it so; before the name, `refs --glob`
is the pattern of this table. An answer that a glob made empty says how many uses the whole repository has. Brackets and braces in a glob are an error. A use has
no package that the syntax shows, so `refs` takes no pattern for qualified names. In C, the qualified name of a
field has its struct, and no directory; use `-p` for that.

Agents ask `refs org.acme.Shop` and `refs Shop.open` all the same. Then the answer is for the last part, which can show more uses
but never fewer. A line before it says so, and how many other declarations have that name, or that none here is the
one asked for, such as a class of a library. `refs Shop.java` stays an error, as no declaration has the name `java`.

`^`, `$`, `\A`, and `\z` are the ends of a name. All forms become one regex, which runs over the table of names. For a glob with a dot, the names that fit its
last part are taken first. A regex for qualified names looks at each declaration.

## Every line

An agent that does not know whether an answer is complete searches again with grep, and that costs more than the question.
So for one name, `refs` accounts for each line that `rg -w NAME` finds, and its first line says so:

- After the uses come the other lines with the word, each with what is around it: `macro`, `code` (such as a local
  variable), `not parsed`, `string`, `comment`, or `text` (a file of no known language). Lines with a declaration are only counted, by
  their declarations.
- With `-k`, the first line counts uses of other kinds left out, in the order of the kinds in the help.
  The count covers the paths, package and language asked for. Tests excluded by `--no-tests` count only as tests.
  For a pattern the count covers all matching names. For a single name the count of other lines follows even
  when there are none, whenever the search for them ran.
- With `-k`, only `macro`, `code`, and `not parsed` are shown, since the others cannot be a use. All are counted.
- With `--no-tests` or `-g`, the sentence is only about the files that these leave: `rg -w NAME finds no other line in the
  files that are left`.
- At most 60 of them are shown. Of more than 300, only their number. With more than 5,000 uses, or with `-p` or `-t`, `refs` does
  not look for them, and does not say that the answer is complete.
- When the syntax shows no use, these lines are the answer, and the exit code is 1.

`-k inherit` alone goes on below the types that it finds, down to the last: `inherit in Low through Middle`. Names are
matched, not types, so it says when several types have the name in the middle.

`--no-tests` leaves out tests by the usual names of directories and files, such as `src/test/`, `x_test.go`, `UserTest.java`, and
`a.spec.ts`, and says how many uses that were.

## Which declaration

When 2 to 8 declarations have the name, `refs` lists them first, as `declaration [1]: …`. Agents asked for them in a call of
its own. A type and its constructors count as one declaration, and so do a function in C and its prototypes. A use has the number of its declaration, as in `call [2] in main`, when its file tells it:

- an import names it, or the module or package before it: `strings.commonPrefixLength`;
- the type before it: `ExceptionsHelper.useOrSuppress`, where the file knows one type of this name that has it;
- nothing is before it, and the scopes around it lead to one declaration: of a type around it, of the file, or of the package
  (types in Java, Kotlin, and C#; everything in Go).

A wrong number is worse than none. So there is none inside of a type with a supertype (Java, Kotlin, C#), which can inherit
the name, in an anonymous class, in a lambda or an extension of Kotlin, and in a class or a namespace of C++. `Shop.open()`
has none when `Shop` has a supertype and the language has overloads. In the other languages, a name alone is never a method.

With `-k call`, a field in Java and Rust is not counted as a declaration of the name, and with `-k type` or `-k inherit` a
method, function, or field is not. The first line says how many were left out.

- in Java, the type of what stands before it has the member: `session.realms().getRealmByName()`. The type comes from the
  declarations of variables, fields, methods, and supertypes, and for a parameter of a lambda from the method that takes the
  lambda. A call has as many arguments as the method has parameters.
- what stands in `<…>` goes along: `flows.stream().filter(flow -> flow.getAlias())`, `map.entrySet()`, and `box.get(Shop.class)`.
  Of the JDK, collections, maps, streams, `Optional`, the types of `java.util.function`, and types that hold one value are
  known. `Shop<?>` and `Shop` without `<…>` hold what the parameter of `Shop` extends.
- an anonymous class has the members of the type that it extends, and `import static` names the type of a method.
- a method of a superclass is meant before the same one of an interface, and a private member is not inherited.

Of several types with the same full name, the one in the module of the file is meant, and else never one that another module
has only for its tests: a module is the directory above `src`.

The variable of `o instanceof Shop s` and of `case Shop s` is known only where Java has it: in the branch for which the test
holds, and after `if (!(o instanceof Shop s)) return;`. Two methods are one, overridden, only when their parameters have the
same types, with their packages; `String...` is `String[]`.

There is none where nothing shows the parameter of a generic method, where two methods have as many parameters, and for what the
compiler adds to an enum. When a supertype is not in the repository, a method that the repository has is taken all the same.

The name in `Info { exact: None }`, `draw(width=1)`, and `{ name: 1 }` is a field or a parameter, and never the function of that
name. In Rust and Go it has the number of the field, when the name of the structure is there.

`refs RealmProvider.getRealmByName` leaves out the uses in Java that are surely of a type that is neither above nor below
`RealmProvider`, and counts them. The others come in groups, each in the order of the paths:

1. surely of `RealmProvider`: the type before the name has this member, whatever overload it is;
2. of a type above or below it, which can be this member when it runs;
3. not known. This is also a call on a type of a library that `RealmProvider` extends. Nothing is dropped only because its type is not known, so the answer never misses a use.

For this, a use needs no certain method: a type that has nothing to do with `RealmProvider` is enough. The parts of a
package, types, local variables, and the members of an imported type that is not in the repository are left out too. In a
class with a supertype that is not here, a name like `StorageException` is taken as the type that the file imports or its
package has. The type can also have the member from a type above it. A member
of a library is left out when `RealmProvider` extends nothing outside of the repository that could have it. A library is what the
repository has no package of, and does not begin as its own packages do: code that is generated can extend types of the
repository. Uses in other languages than Java and Kotlin are left out. With more than 20,000 uses of the name there are no
groups. The calls that javac resolves in Keycloak and Elasticsearch are the check: none may be lost, and none of group 1
may be wrong.

The first line says how many uses have a number.
With more than 5,000 uses there are no numbers, and the first line says so. More than 8 declarations are only counted.

`-k inherit` alone says that all levels are in the answer. Without that sentence, agents asked for the types below each type.
And when nothing inherits from the type, the answer says so in these words.

`-l` prints only the names of the files, as in rg: those with a use, and those with a line of the kinds macro, code, or not
parsed, which can be one. The first line of the full answer goes to stderr, so that the names can go into a pipe. Agents
asked for it, and after the error they searched again with `rg -l`.

An empty answer names the filters that were given. Agents also give the file that declares a name, to say which one they
mean: `refs findById .../PolicyStore.java`. A path limits where the uses are, so the answer is empty, and it has the command
that they need: `refs PolicyStore.findById`.

## The Linux kernel

Its macros are not of the language C, so the parser is helped, and each byte stays at its place:

- Annotations between the type and the name, as in `static void __sched notrace __schedule(int mode)`, are hidden from the
  parser, unless one of them can be the type (`static __wsum fold(…)`), or lines with macros stand before.
- `SYSCALL_DEFINE4(openat, int, dfd, …)` and `COMPAT_SYSCALL_DEFINE…` declare the function `openat`. `def sys_openat` finds it too.
- `for_each_node(id) free(id);` in a function is a use of `free` and declares nothing.

`def NAME` lists definitions first, then prototypes, then fields.

## Local variables

`refs` leaves out the uses of a local variable or a parameter: they are of no use to other files. A name is a local only
where the syntax allows nothing else. Where it leaves a doubt, the name is a use and is shown.

- The innermost scope that declares the name decides. `global x` and `nonlocal x` in Python, `extern int x;` in a C
  function, and an import or a function declaration inside of a function say that the name is no local there.
- A name is not yet a local where its value is computed: `size := size()`, `let size = size();`, `for (Item items : items)`,
  the default value and the type of a Python parameter, the first `in` of a comprehension.
- A field, a type, a module, and what stands before `::` in Rust are never locals, and neither is a called name in C, which
  can be a macro. The short forms `{ size }` in JavaScript and `Job { size }` in Rust use the field as well.
- In C++, a variable in the condition of an `if` is of that `if`, `for (auto items : items)` and `[size = size]` read the outer
  name, and `a::size` is never a local.
- `var` in JavaScript is of the function, or without one of the file.
- Where the parser found an error, no name is a local. So is the last name in `container_of(work, struct job, work)`: no
  C function takes a type as an argument, and `typeof(*job)` is one. The same holds for a last argument that repeats an
  earlier one in a macro such as `list_for_each_entry(job, list, list)`.

In Kotlin, the parameters of a class without `val` or `var` are no declarations, and the uses of their names are shown.

Not known: a field that a class inside of a function inherits, when a variable of that function has its name.

## Import paths

Each part of the path of an import is a use: in `import a.Outer.Inner;` the syntax does not tell whether `Outer` is a
package or a class. These uses have the kind `path` and come after all others, since a part such as `org` is in most files.
The last name has the kind `import`, and so has the class in a Java `import static`. In Go, the last part of the path counts, and
in JavaScript and C none does, since they name files.

## Not found

- Uses inside the body of a C macro: `refs` shows them as lines with the word.
- Declarations that a C macro makes, such as `SYSCALL_DEFINE3(...)` or `DEVICE_ATTR_RO(...)`. For the parser these are calls.
- Python fields that only `self.name = ...` declares; JavaScript properties that are no functions. Their uses are found.
- The names in a Rust format string, as in `"{name}"`.
- Python takes `é` as one letter and `é` as a letter with an accent for the same name; here they are two.
- Kotlin: the type that a call or a property has without naming it. A label is found by `return@name`, and `this@Name` is a use of
  the type. The uses in a `get()` or `set(value)` on a line of its own belong to the class around the property.
- `await using x = ...` in TypeScript and JavaScript: `x` is shown as a use, and not known as a variable.
- C#: operators, indexers, conversions, and finalizers are no declarations; the uses in them are found. What a `global using` in
  another file opens is not known, so such a type is `[elsewhere]`. A second head for one body, in an `#else`, is no
  declaration, and its names are uses.
- C++: conversions such as `operator bool`, and that a member is private. `package` and `-p` know directories, not namespaces;
  a namespace is in the qualified name: `symbols --glob 'acme.shop.**'`.
- Go files with `new(expression)`: the grammar does not know it yet and skips a part. In Kubernetes that is 257 of
  18,390 files.
- What the parser skips in a file with an error. Half of the C files of Linux have one, nearly always a macro that is
  no C by itself; the parser goes on behind it. `outline` says so.
- Anything in a file over 2 MB, a binary one, or one that the parser cannot handle in time. When nothing is
  found, the answer has the number of such files.

An empty answer of `refs` says how many uses the whole repository has when only a path, `-k`, `-p`, or `-t` left them out.
An agent must not take a name for unused because it searched in the wrong place.

## Files

Symbols belong to the [text index](search.md#index): each shard `<id>.shard` gets a file
`<id>.<fingerprint>.symbols` next to it, with what the files of that shard declare and use. The first command that
needs symbols writes them. **A repository where nobody asks for symbols pays nothing.**

The manifest, the check of the disk, the renewal, and the deletion are those of the text index. A file that
changed since is parsed for the one command, into a table of the same form in memory. Without an index, all
files are. Building has its own lock, `symbols.lock`, so that text searches do not wait for a parser.

A symbols file is memory-mapped, written once, and never changed. It has fixed-size records that name each other
by number, little-endian `u32`:

| Section | Record |
|---|---|
| header | magic, fingerprint, and the number of records of each section |
| files | package, end of its declarations, end of its imports, flags (language, has errors, left out) |
| names | text offset, length, end of its places in *named*, end of its references. Sorted by text |
| decls | name, parent declaration or the name of the type it belongs to (`func (s *Shop) Open()`, `impl Shop`), start of the name, start and end of the signature, kind and flags |
| named | declaration numbers, by name |
| refs | kind and offset, and the declaration or file around it; by name |
| imports | name, flags |
| text | the names, sorted, one a line |

A query walks the records where they are, and all shards at the same time. A name is found by binary search. A
regex runs over the text of all names at once, as `rg` does over a file, and each name is stored once per shard,
so it reads a small part of the file.
Nothing is read into a graph in memory first.

- **Package.** Only the name that is declared in the file is stored. The rest depends on other files: [Packages](#packages).
- **Edges.** A reference points to the declaration around it, a declaration to its parent, and a file to its
  imports. There is no edge from a reference to its declaration: that depends on other shards, and one edit
  would make it wrong. `def` and `refs` find it by name when they are asked.
- **Damage.** Every offset and number is checked when it is read. A wrong one marks the table as damaged; the
  file is deleted, built again, and the command asked again. A changed bit that stays in range is not noticed.
- **Fingerprint.** It covers the format, the grammars, and the queries. It is in the name of the file
  too: after an update an agent may still run the old redvig, and each version keeps its own symbols. Those of another
  version are deleted when they are older than three days and the index or its symbols are written.

## Limits

- **2 MB** for a source file. In Linux that leaves out 59 files, generated tables of registers with 27% of
  the bytes.
- **Time** of the processor for one file: 2 s and 3 µs for each byte. Real files take at most 0.2 µs for a byte. Only
  text that is no program gets there: error recovery can take time that grows with the square of its length.
  This is the one limit that depends on the machine, but not on how busy it is: time on the clock would leave
  good files out of the index of a busy machine.
- **Paths of the parser.** At the end of a broken file it collects each way through its stack, in one step that
  cannot be interrupted. `tools/tree_sitter/bounded_paths.patch` limits these to 64.

## A language

A language is a grammar, a query file, and a sample; the code has no rule about a single one.

1. Add the crate of the grammar to `cli/redvig/Cargo.toml` and `cli/BUILD.bazel`, and to the list of grammars in
   `MODULE.bazel`, which compiles its C code with Bazel's own toolchain. Add `licenses/<crate>.cdx.json`.
2. Write `cli/redvig/src/symbols/languages/<name>.scm`, and one line in `languages.rs`: name, extensions, and
   what an import names (`Imports`): a package, a file, a directory, or a module.
3. Write `cli/redvig/testdata/symbols/<name>.<extension>`, add it to the `samples` test, and read the result, `<name>.txt`, line by line.
4. Compare a large repository with universal-ctags, and measure the binary.

The captures of a query:

| Capture | Meaning |
|---|---|
| `@def.outer` | a declaration that belongs to what is around the innermost one, such as a field in the parameters of a constructor |
| `@def` | a declaration; the names inside belong to it |
| `@name.<kind>` | the name of a declaration, and its kind |
| `@body`, `@annotation` | not part of the signature |
| `@private` | other files, or in Go other packages, cannot name it. On the name itself, it is for that name alone |
| `@owner`, `@owners` | the type that a declaration outside of it belongs to, and `a::b::c`, the names around `c` |
| `@top` | a declaration that is never local |
| `@scope`, `@param`, `@local` | where local names end; a parameter; the name of a local. In a `@scope.whole` a name counts from the beginning |
| `@after`, `@outside` | a local that is declared in it counts only after it; a part of a scope where its names do not count |
| `@assigned` | a pattern that is assigned to: its names are uses |
| `@members` | the body of a type: a scope, but its names are declarations and no locals |
| `@global`, `@nonlocal` | the name is not of this scope, but of the file, or of the scope around it |
| `@hoisted`, `@function` | locals that are declared in it count in the whole `@function` |
| `@doubt`, `@use` | no name in it is a local; a use, whatever else the name is |
| `@bind`, `@bind.from`, `@bind.item`, `@bind.name` | an import of one name, its module, the name there, and the name here. `@bind.path` is the first two, as in `a.b.C` |
| `@parts`, `@part` | the path of an import, and a part of one |
| `@package`, `@path`, `@static`, `@wildcard` | the package, and the parts of an import. The last part of a `@path.member` is a name |
| `@call`, `@type`, `@inherit`, `@import`, `@other` | a reference. With `.member` it is never a local variable |
| `@skip`, `@ignore` | nothing inside counts; this name does not count |
| `@_...` | only for a predicate |

When two patterns name the same node, the first in the file counts.

## Measured

Release build, Apple M-series with 18 cores, other work running; medians of 11 runs.

| | keycloak (Java) | Linux (C) |
|---|---|---|
| Source files, bytes | 8,881, 56 MB | 65,489, 1,505 MB |
| Declarations, references | 125,337, 1,479,846 | 5,860,878, 22,773,587 |
| Text index: build, size | 0.2 s, 99 MB | 0.9 s, 1,808 MB |
| Symbols: build, memory, size | 0.3 s, 0.2 GB, 21 MB | 6.3 s, 2.3 GB, 551 MB |
| `def NAME` | 13 ms | 53 ms |
| `def` from a place | 20 ms | 69 ms |
| `symbols`, a regex | 16 ms | 55 ms |
| `symbols --glob '*…'`, `--camel` | 18 ms, 13 ms | 96 ms, 83 ms |
| `symbols --qualified`, or a glob with a dot | 15–27 ms | 0.3 s |
| `refs NAME` | 14 ms | 53 ms; 106 ms for 212,622 uses |
| `package`, `package NAME` | 13 ms, 13 ms | 62 ms, 58 ms |
| `outline` of an unchanged file, any language | 3–4 ms | 3–4 ms |
| for comparison: `rg -l NAME` | 16 ms | 69 ms |
| `symbols` after the edit of one file | 24 ms | 89 ms |
| `symbols` after a renewal for 300 new files | 0.24 s | 0.24 s |

Kubernetes, 18,390 Go files: 487,054 declarations and 4,855,416 references; the symbols are built in 1.3 s and take
64 MB, next to a text index of 303 MB; `def` and `symbols` take 18 ms, `def` from a place 22 ms, and `refs` with 30,000
uses 29 ms. `package` takes 32 ms: it looks for a `go.mod` in 5,000 directories.

Most of each time is the check of the disk. The text index is built and searched as fast as before the symbols
were added, to within the noise of the measurement.

| Binary | macOS arm64 | Linux x64 |
|---|---|---|
| Without symbols | 3.66 MB | 4.43 MB |
| tree-sitter, its query engine, and the commands | 0.42 MB | 0.49 MB |
| Java | 0.41 MB | 0.43 MB |
| C | 0.63 MB | 0.61 MB |
| All of these | 5.12 MB | 5.96 MB |

Each further grammar, compiled alone for macOS arm64 with `-Os`: Go 0.21 MB, JavaScript 0.41 MB, Python 0.45 MB,
Rust 1.11 MB. The first three take the macOS binary from 5.15 to 6.29 MB, and Rust to 7.48 MB.
TypeScript is two grammars, for `.ts` and `.tsx`: 2.85 MB, and a binary of 10.37 MB. C++ takes
3.44 MB, and the binary 13.84 MB. Kotlin is the largest, and takes it to 20.54 MB. C# adds 6.6 MB, to 27.4 MB. A parser table packs to about a
tenth in the download.
The start of redvig and `rg` take the same time with the larger binary.

**Compared with universal-ctags 6.1.0**, 2,000 random files each, by file, name, and line:

| | both | only ctags | only redvig |
|---|---|---|---|
| Java (keycloak) | 29,123 | 52 | 786 |
| C (Linux) | 203,948 | 4,309 | 1,051 |
| Go (Kubernetes) | 59,206 | 70 | 4,178 |
| Python (intellij-community) | 11,849 | 142 | 339 |
| Rust (intellij-community, 1,289 files) | 31,887 | 552 | 656 |

Without what redvig leaves out by design: receivers, `impl` blocks, packages, import aliases, embedded fields, parameters, and local
variables.

- Java, only ctags: 49 enum constants and 3 fields that are none, such as `DEFAULT.getOptions` and
  `File.separator`. Only redvig: members of anonymous classes, and records.
- Go, only ctags: after `new(expression)`. Only redvig: types and fields inside of functions and anonymous structs.
- Python, only ctags: 61 lambdas in local variables, and files that are broken on purpose, which are test data of an
  IDE. Only redvig: fields without a value.
- Rust, only ctags: 489 times `fn` as a constant, from `const fn`, and statics in functions. Only redvig: fields of enum
  variants, and declarations in functions.
- TypeScript (Keycloak, 1,076 files): 5,823 in both. Only ctags: local variables, parameters, imports, and
  misread words, such as `_000` of `15_000`. Only redvig: fields of types, methods in objects, and constructors.
- C++, without counting parameters and `using` names. Abseil, 889 files: 23,108 in both, 615 only in ctags, of them 272
  functions and 210 prototypes, many of them conversions or near a macro; 6 classes. RocksDB, 1,430 files: 59,064 in both,
  732 only in ctags, of them 618 prototypes.
- JavaScript, 195 files, was only read through: ctags lists each property of an object, and many of the files are
  minified.
- C, only ctags: 3,520 "prototypes", in the sample calls of macros like `EXPORT_SYMBOL_GPL(...)`; 306 functions,
  mostly made by macros like `SYSCALL_DEFINE5`; the rest is near a macro that the parser cannot read, and real: 191
  variables, 121 enumerators, 73 macros, 62 members, and 36 others. Only redvig: declarations behind attributes
  and macros, and wrong ones, where a macro looks like a type or a name (`__maybe_unused`).

## C++

- A `.h` file is C++ when a line begins as only C++ can: `namespace`, `template <`, `class X`, `public:`, `using X =`. In Linux
  that is so for 8 of 27,355 headers, and in Abseil for 361 of 390; the others have macros alone, and are read as C.
- The parser does not see macros in three places where the grammar has none, and would lose the declaration:
  `class SHOP_API Shop {`, `SHOP_NAMESPACE_BEGIN` before a declaration, and `int size GUARDED_BY(lock);`. They are blanks for
  the parser, and still uses of the macro. Without this, 78 classes and 261 namespaces of Abseil were missing; now 6 and 1.

## C#

- **All branches of an `#if` count.** The grammar reads the first and skips the others. Where each branch is whole in itself, the lines
  `#elif` and `#else` are blanks for the parser. Else, as with two heads for one body, each word of the skipped ones is a use
  (`branches.rs`). So is each word that the parser did not understand.
- `refs OldAttribute` also finds `[Old]`, and `def` from `[Old]` finds `OldAttribute`.
- When a file has several namespaces, it has no package, and the qualified name of each declaration has its namespace.
- The parameters of a class are no declarations, as in Kotlin, and those of a record are fields.

Compared with the C# compiler (Roslyn), file by file, by line and name:

| | files | declarations | not found | uses | not found |
|---|---|---|---|---|---|
| dotnet/runtime | 3,000 | 74,274 | 94 | 539,156 | 0 |
| dotnet/runtime, other files | 3,000 | 73,553 | 21 | 554,556 | 0 |
| dotnet/aspnetcore | 4,000 | 49,430 | 28 | 554,761 | 0 |

The files without a found declaration have a second head in an `#else`, or something that the grammar does not know, such as an assignment to
`__refvalue`. Of the uses, only those are counted as missing that are no local variable and not `nint` or `nuint`; the compiler alone
cannot tell that for `foreach ((a, b) in all)`, which was checked by hand. redvig shows more: the names in branches that the compiler
leaves out, labels of tuples and arguments, and parameters of classes.

## Corrections to the first proposal

[The proposal](https://github.com/jonnyzzz/redvig/issues/37) differs from this in:

- No table of packages: `package` walks the file records in the time that the check of the disk takes anyway.
- A lock of its own: with a shared one, a text search would wait for seconds in a large repository.
- No edges from references to declarations, see above.

## Tests

The calls that agents make most, taken from their saved runs, stand with their complete answers in
`cli/redvig/tests/agent_calls/calls.txt`, for the small repository in `repo.txt` beside it.
`//cli:agent_calls_test` asks them without the index, with a new index, with a warm one, after a file
changed, and over MCP. To profile them, repeat each call on the warm index and print the median time:

    ./bazelw test --config=release //cli:agent_calls_test --test_env=REDVIG_PROFILE=20 --test_arg=with_a --test_arg=--nocapture --test_output=all

`//cli:symbols_test` runs the real binary with and without the index: each command; each kind of change on the
disk; patterns; syntax errors; damaged files; parallel processes; and MCP against the CLI. `//cli:unit_tests` has the
samples of the languages, and hard input for the parser.
