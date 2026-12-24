<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Version control in the IDE

What the IDE knows about local changes, and when to use git in your shell instead.

Use `git` in your shell for the log, blame, diffs, branches, and commits. It is faster and knows more. After it changed files,
tell the IDE (`ide guide files`, "Tell the IDE about changes from outside").

The IDE helps when you want to work on the changed code: for example, inspect only the files that differ.

```kotlin
import com.intellij.openapi.vcs.changes.ChangeListManager

val changes = ChangeListManager.getInstance(project)
val files = readAction { changes.allChanges.map { "${it.type} ${(it.virtualFile?.path ?: it.beforeRevision?.file?.path)}" } }
println("${files.size} changed files")
files.sorted().take(100).forEach { println(it) }
println("not in version control: " + changes.unversionedFilesPaths.take(50).joinToString("\n") { it.path })
```

The IDE updates this list in the background. After an edit, wait for it:

```kotlin
import com.intellij.openapi.vcs.changes.ChangeListManager
import com.intellij.openapi.vcs.changes.VcsDirtyScopeManager

VcsDirtyScopeManager.getInstance(project).markEverythingDirty()
val updated = CompletableDeferred<Unit>()
ChangeListManager.getInstance(project).invokeAfterUpdate(true) { updated.complete(Unit) }
updated.await()
println("${ChangeListManager.getInstance(project).allChanges.size} changed files")
```
