<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# What your code has in scope

The properties and helpers of a script: output, read and write actions, files, inspections, and patches.

Already imported:

- `com.intellij.openapi.`: `application.*`, `command.*`, `editor.*`, `fileEditor.*`, `project.*`, and `vfs.*`;
- `com.intellij.psi.*`, `com.intellij.psi.search.*`, `com.intellij.psi.search.searches.*`, and `com.intellij.psi.util.*`;
- `kotlinx.coroutines.*`, and `seconds` and `minutes` of `kotlin.time.Duration`.

Everything else needs an `import` line.

| Name | What it does |
|---|---|
| `project` | The project that redvig chose for this run |
| `disposable` | Ends with the run. Give it to listeners, so that they go away |

## Output

Only what you print comes back.

| Name | What it does |
|---|---|
| `println(a, b)` | The values, separated by spaces. Works from any thread |
| `printJson(value)` | Maps, lists, and data classes as JSON |
| `printCsv(headers, rows, dictColumns)` | A table. A value in `dictColumns` is printed once, and then as a short ID |
| `printToon(value)` | The shortest form for a list of records with the same keys |
| `printException(message, e)` | An exception with its stack trace. The run goes on |
| `progress(message)` | What the code does now. It is not a part of the output |

```kotlin
val files = findProjectFiles("src/**/*.java")
val rows = readAction { files.map { listOf(it.parent.path, it.name, it.length) } }
printCsv(listOf("directory", "file", "bytes"), rows, dictColumns = setOf("directory"))
```

## Reading and writing

`ide guide threading` says when to use which.

| Name | What it does |
|---|---|
| `readAction { }` | Read PSI, documents, and the project model |
| `smartReadAction { }` | The same, when the indexes are ready. For every search |
| `writeAction { }` | Change files, documents, and PSI |
| `syncDocuments()` | Saves what is in memory, and reads what changed on the disk |
| `waitForSmartMode()` | Waits until the indexing is over |
| `awaitConfiguration()` | Waits for the import of the project, downloads, and indexing |

## Files

Paths are relative to the project directory, or absolute.

| Name | What it does |
|---|---|
| `findProjectFile(path)` | The `VirtualFile`, or null. Reads the newest state from the disk |
| `findProjectPsiFile(path)` | Its parsed code, or null |
| `findFile(path)`, `findPsiFile(path)` | The same, for an absolute path |
| `findProjectFiles("src/**/*.java")` | The files that match, sorted. `**/` stands for at least one directory |
| `projectScope()`, `allScope()` | Where to search: the project, or also its libraries |
| `applyPatch(diff)` | Applies a unified diff, all or nothing: `ide guide files` |

Call the `find` functions outside of `readAction { }`: inside, they cannot look at the disk.

## Checking

| Name | What it does |
|---|---|
| `runInspectionsDirectly(file)` | The problems by inspection, and `failedTools`: `ide guide inspections` |
| `waitForEditorHighlighting(file)` | Waits for the analysis of a file that is open. False when it did not end |
| `getHighlightsWhenReady(file)` | What the editor underlines, errors included |

They all are ordinary functions around the IntelliJ API. When you need more, call that API: `ide guide find-api`.
