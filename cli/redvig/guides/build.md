<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Build, and check an edit

Compile with the IDE, get the errors as data, and decide whether a change is good.

## Is the change good?

Check in this order, and stop at the first failure:

1. **It compiles.** Use the examples below, or the project's own build in your shell.
2. **The changed files have no new problems**: `ide guide inspections`.
3. **The tests that touch it pass**: `ide guide tests`.

"Nothing found" and "the check did not run" look the same when you print only a list. Always print that the check ran, on what,
and how it ended. A build that was cancelled, a test filter that matched nothing, or a missing file is not a success.

## Build the project with the IDE

`make` compiles what changed, with the IDE's own incremental compiler.

```kotlin
import com.intellij.openapi.compiler.CompileContext
import com.intellij.openapi.compiler.CompilerManager
import com.intellij.openapi.compiler.CompilerMessageCategory
import com.intellij.openapi.fileEditor.FileDocumentManager
import com.intellij.openapi.fileEditor.OpenFileDescriptor
import com.intellij.openapi.module.ModuleManager

val moduleName: String? = null   // null: the whole project

val compiler = CompilerManager.getInstance(project)
val scope = if (moduleName == null) compiler.createProjectCompileScope(project) else {
    val module = readAction { ModuleManager.getInstance(project).findModuleByName(moduleName) } ?: error("no module $moduleName")
    compiler.createModuleCompileScope(module, true)
}
val done = CompletableDeferred<Pair<Boolean, CompileContext>>()
withContext(Dispatchers.EDT) {
    FileDocumentManager.getInstance().saveAllDocuments()
    compiler.make(scope) { aborted, _, _, context -> done.complete(aborted to context) }
}
val (aborted, context) = done.await()
val errors = context.getMessages(CompilerMessageCategory.ERROR)
println(if (aborted) "ABORTED" else if (errors.isEmpty()) "OK" else "${errors.size} errors")
errors.take(30).forEach { message ->
    val place = message.navigatable as? OpenFileDescriptor
    println("${message.virtualFile?.path}:${place?.line?.plus(1)}: ${message.message}")
}
```

- `compiler.rebuild { }` in place of `make(scope) { }` compiles everything again. In a large project that takes long; set
  `--timeout`.
- For a Maven or Gradle project this is a fast check, not the last word: code generators and plugins of the build do not run.
  Finish with the real build, in your shell or as in `ide guide maven` and `ide guide gradle`.

## Build as the Build menu does

This follows the project's setting, so it runs Gradle when the IDE leaves builds to Gradle. It says only whether it worked.

```kotlin
import com.intellij.task.ProjectTaskManager
import org.jetbrains.concurrency.await

val result = ProjectTaskManager.getInstance(project).buildAllModules().await()
println(if (result.isAborted) "ABORTED" else if (result.hasErrors()) "ERRORS" else "OK")
```
