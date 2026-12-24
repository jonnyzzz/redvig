<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Inspections and quick fixes

Get errors and warnings of files, find the name of an inspection, and apply its quick fix.

`runInspectionsDirectly` runs the inspections of the project's profile on one file. It needs no open editor and no focus. It
does not replace a compiler: an edit can break a file that you did not inspect. See `ide guide build`.

## Inspect some files

```kotlin
import com.intellij.codeInspection.ProblemDescriptorUtil

val paths = listOf("src/demo/PoliteGreeter.java", "src/demo/Main.java")

for (path in paths) {
    val file = findProjectFile(path) ?: error("no file $path")
    val result = runInspectionsDirectly(file)
    val lines = readAction {
        result.flatMap { (inspection, problems) ->
            problems.map {
                val message = ProblemDescriptorUtil.renderDescriptionMessage(it, it.psiElement, ProblemDescriptorUtil.TRIM_AT_TREE_END)
                "$path:${it.lineNumber + 1} [$inspection] $message"
            }
        }
    }
    println("$path: ${lines.size} problems")
    lines.take(50).forEach { println("  " + it) }
    result.failedTools.forEach { println("  did not run: ${it.toolId}: ${it.error}") }
}
```

"0 problems" counts only when no inspection is in the "did not run" list. Unused imports, methods, and fields are not in the
result: the editor's analysis finds them, as below.

To inspect a module, take the files from `findProjectFiles("src/main/**/*.java")`, and a few dozen for each run.

## Syntax errors, unresolved names, and unused code

The editor's own analysis finds these. The file must be open for it:

```kotlin
import com.intellij.lang.annotation.HighlightSeverity
import com.intellij.openapi.fileEditor.FileEditorManager

val path = "src/demo/Main.java"
val file = findProjectFile(path) ?: error("no file $path")
withContext(Dispatchers.EDT) { FileEditorManager.getInstance(project).openFile(file, false) }
check(waitForEditorHighlighting(file)) { "the analysis did not finish; compile instead" }
val errors = getHighlightsWhenReady(file, HighlightSeverity.ERROR.myVal)
println("${errors.size} found")
errors.forEach { println("${it.severity} at offset ${it.startOffset}: ${it.description}") }
```

With `HighlightSeverity.WARNING`, it also lists unused code. It may be late or incomplete when the IDE's window is hidden. For
errors, a build is the reliable check.

## The names of the inspections

```kotlin
import com.intellij.profile.codeInspection.InspectionProjectProfileManager

val word = "unused"
println(readAction {
    InspectionProjectProfileManager.getInstance(project).currentProfile.getInspectionTools(null)
        .filter { word in it.displayName.lowercase() || word in it.shortName.lowercase() }
        .joinToString("\n") { "${it.shortName}  ${it.language ?: "any"}  ${it.displayName}" }
})
```

## Run one inspection and apply its fix

First print the fixes. Then set `apply` to the text of the one that you want.

```kotlin
import com.intellij.codeInspection.InspectionEngine
import com.intellij.codeInspection.ProblemDescriptorUtil
import com.intellij.codeInspection.ex.LocalInspectionToolWrapper
import com.intellij.openapi.command.writeCommandAction
import com.intellij.openapi.progress.EmptyProgressIndicator
import com.intellij.profile.codeInspection.InspectionProjectProfileManager
import com.intellij.psi.PsiDocumentManager

val path = "src/demo/PoliteGreeter.java"
val inspection = "FieldMayBeFinal"
val apply: String? = null

val file = findProjectPsiFile(path) ?: error("no file $path")
val problems = smartReadAction {
    val tool = InspectionProjectProfileManager.getInstance(project).currentProfile.getInspectionTool(inspection, file)
    check(tool is LocalInspectionToolWrapper) { "no local inspection $inspection" }
    InspectionEngine.inspectEx(
        listOf(tool), file, file.textRange, file.textRange, false, false, true, EmptyProgressIndicator(),
    ) { _, _ -> true }.values.flatten()
}
readAction {
    problems.map { p ->
        val message = ProblemDescriptorUtil.renderDescriptionMessage(p, p.psiElement, ProblemDescriptorUtil.TRIM_AT_TREE_END)
        "${p.lineNumber + 1}: $message -> ${p.fixes?.joinToString { it.name }}"
    }
}.forEach { println(it) }

if (apply != null) {
    val problem = problems.first()
    val fix = problem.fixes?.firstOrNull { it.name == apply } ?: error("no fix '$apply'")
    writeCommandAction(project, apply) {
        fix.applyFix(project, problem)
        PsiDocumentManager.getInstance(project).commitAllDocuments()
    }
    syncDocuments()
    println("applied: $apply")
}
```

- Apply one fix, then inspect again: the other results can be out of date after a change.
- `LocalInspectionTool` works on one file. Global inspections, such as unused public methods, need Code | Inspect Code; for a
  single method, count its usages (`ide guide navigate`).
- In Rider, the C# analysis runs in another process and is not available here.
