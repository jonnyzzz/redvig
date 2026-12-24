<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Start here: work with the IDE

When to use the IDE, how to run code in it, and what to do when a run fails.

`redvig ide run` compiles Kotlin and runs it inside a JetBrains IDE that has your project open. The code
can use everything that the IDE itself uses: the project model, the parsed and resolved code (PSI), the
indexes, refactorings, inspections, builds, tests, and the debugger.

## Which tool

| You want to | Use |
|---|---|
| Find text, a file name, a config key, a comment | `redvig rg`, `redvig find` |
| Read a file | `redvig cat`, `redvig sed -n '10,40p' FILE` |
| Change a few lines | your own edit tool, then `ide guide build` to check |
| All usages of a method, not of the word | the IDE: `ide guide navigate` |
| Implementations, overrides, callers | the IDE: `ide guide hierarchy` |
| Rename, move, change a signature, extract | the IDE: `ide guide rename`, `ide guide move`, ... |
| Errors and warnings without a full build | the IDE: `ide guide inspections`, `ide guide build` |
| Find code by its shape | the IDE: `ide guide structural-search` |
| Run a test and get its result as data | the IDE: `ide guide tests` |
| See values while a program runs | the IDE: `ide guide debug` |

Text search is faster than a run in the IDE, which compiles your code first. Use the IDE where text gives a
wrong answer: overloads, common names, inheritance, generated code, and changes across many files.
Do not start `git`, `docker`, or a build from Kotlin. Use your shell for them.

## The first run

```sh
redvig ide                                  # the running IDEs and their projects
redvig ide run -e 'println(project.name)'   # in the project around the working directory
redvig ide run --project demo script.kt     # a file, and a project by its name or path
```

Is there no IDE, or not your project? `ide guide connect`.

As the MCP tool `ide`, pass the same words as `args`: `["run", "-e", "println(project.name)"]`. Set `cwd` to a
directory of the project. For code of more than a few lines, that is easier than shell quoting.

## The code

- It is the body of a `suspend` function. Write statements, no `main` and no class around them.
- `import` lines come first.
- Only what you print comes back. The value of the last line is dropped.
- `return` ends the run early. `error("why")` ends it as failed, with exit code 1.
- `project` is the open project. `ide guide api` lists the rest that is in scope.
- Each run is new: no variable stays from the run before. Changes to the project stay, of course.

```kotlin
import com.intellij.openapi.roots.ProjectRootManager

val roots = readAction { ProjectRootManager.getInstance(project).contentSourceRoots.map { it.path } }
if (roots.isEmpty()) {
    println("${project.name} has no source roots; is it imported yet?")
    return
}
println(roots.joinToString("\n"))
```

## Work in small steps

1. **Look.** Find the element, and print what you found: its name, its file, the number of usages.
2. **Change.** One refactoring for each run.
3. **Check.** Compile, inspect, or test (`ide guide build`). A run without an exception does not prove that the
   change is right.
4. Look at `git diff` before you say that it is done.

Print little. Cut long lists with `take(50)`, and print the full count next to them.

## When a run fails

| Message | What to do |
|---|---|
| `unresolved reference` | Add the import. To find the package: `ide guide find-api` |
| `suspension functions can only be called within coroutine body` | You called `readAction` or `delay` in a plain function or in `writeAction { }`. Write `suspend fun`, or move the call out |
| `Read access is allowed from inside read-action only` | Put the read into `readAction { }` |
| `Access is allowed from Event Dispatch Thread (EDT) only` | Put the call into `withContext(Dispatchers.EDT) { }` |
| `IndexNotReadyException` | Use `smartReadAction { }` |
| It names an open dialog | `ide guide screen` |
| `cancelled after` | Set a longer `--timeout`, or start the work in one run and read the result in the next |

The line in a compile error is the line of your code. Fix it and run again. Do not fall back to text search
because of one compile error.

The examples in the guides use a small project: the interface `demo.Greeter` with `greet(String name)`,
`demo.PoliteGreeter` that implements it, `demo.Main` that calls it, and `demo.GreeterTest`. Put in your names.
