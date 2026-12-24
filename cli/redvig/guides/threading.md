<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Threads, read actions, and write actions

Which wrapper each call needs, and what its error message means.

Your code starts on a background thread. The IDE changes its model of the code all the time, so reads and
writes need a lock.

| You do this | Put it into |
|---|---|
| Read PSI, documents, modules, roots | `readAction { }` |
| Search with an index: `findClass`, `ReferencesSearch`, `FilenameIndex` | `smartReadAction { }`, which also waits until the index is ready |
| Write files: `VfsUtil.saveText`, `createChildData`, `delete` | `writeAction { }` |
| Change PSI or documents, so that the user can undo it | `writeCommandAction(project, "Name") { }` |
| Run a refactoring processor: `processor.run()` | `withContext(Dispatchers.EDT) { }` |
| Open an editor, run an action, start a run configuration | `withContext(Dispatchers.EDT) { }` |

## Rules

1. **Read first, then write.** Compute the new text outside, and only save it inside the write action.
2. **Never use `runBlocking` or `Thread.sleep`.** The code is already a coroutine: call suspend functions, and
   use `delay`.
3. **No suspend calls in `readAction`, `smartReadAction`, or `writeAction`.** Their bodies are plain functions.
4. **A read action can start again** when a write action needs the lock. Do not print or change anything in it.
   Return a value, and print that.
5. **Return strings and numbers from a read action, not PSI**, when you only want to print them. An element that
   you keep can be invalid later; check `element.isValid`, or keep a `SmartPsiElementPointer`.
6. **Do not refresh files in a read action.** It can block for ever. `findFile` and `findProjectFile` read the
   newest state from the disk, so call them outside.
7. **Never catch `CancellationException` or `ProcessCanceledException`** without throwing it again.
8. **Do not run a refactoring processor in `writeAction { }`.** It starts its own.

```kotlin
import com.intellij.openapi.command.writeCommandAction
import com.intellij.openapi.fileEditor.FileDocumentManager

val file = findProjectFile("src/demo/PoliteGreeter.java") ?: error("no such file")

// Read, and leave with plain values.
val (document, offset) = readAction {
    val document = FileDocumentManager.getInstance().getDocument(file) ?: error("not a text file")
    document to document.text.indexOf("public class")
}
check(offset >= 0) { "the class is not there" }

// Write, as one step for undo.
writeCommandAction(project, "Add a comment") {
    document.insertString(offset, "/** Greets with a prefix. */\n")
}
syncDocuments()
println("done")
```

## A function of your own

A function that calls a suspend function is a suspend function too.

```kotlin
import com.intellij.openapi.vfs.VirtualFile
import com.intellij.psi.PsiManager

suspend fun language(file: VirtualFile): String =
    readAction { PsiManager.getInstance(project).findFile(file)?.language?.displayName ?: "none" }

for (file in findProjectFiles("src/**/*.java").take(20)) {
    println(file.name, language(file))
}
```

## Wait for the import of a project

After a project opens, or a build file changes, the IDE imports and indexes it. `waitForSmartMode()` waits for the
index. This waits for everything, the import included:

```kotlin

awaitConfiguration()
println("ready")
```

It only waits. To start an import, see `ide guide maven` and `ide guide gradle`.
