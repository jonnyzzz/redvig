<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Structural replace

Change all code of one shape into another, in the whole project, as one step for undo.

Read `ide guide structural-search` first: the pattern, its conditions, and its rules are the same. In the replacement, a hole is
`$x$`.

First run it with `replace = false` and look at the matches.

```kotlin
import com.intellij.ide.highlighter.JavaFileType
import com.intellij.openapi.command.writeCommandAction
import com.intellij.psi.PsiDocumentManager
import com.intellij.structuralsearch.MatchOptions
import com.intellij.structuralsearch.Matcher
import com.intellij.structuralsearch.plugin.replace.ReplaceOptions
import com.intellij.structuralsearch.plugin.replace.impl.Replacer
import com.intellij.structuralsearch.plugin.util.CollectingMatchResultSink

val replace = false
val search = "System.out.println('_x);"
val replacement = "java.util.logging.Logger.getGlobal().info(${'$'}x${'$'});"

val options = MatchOptions().apply {
    fillSearchCriteria(search)
    setFileType(JavaFileType.INSTANCE)
    isRecursiveSearch = true
    isSearchInjectedCode = false
    scope = projectScope()
}
val replaceOptions = ReplaceOptions(options).apply {
    setReplacement(replacement)
    isToReformatAccordingToStyle = true
    isToShortenFQN = true   // writes imports for full class names
}
readAction {
    Matcher.validate(project, options)
    Replacer.checkReplacementPattern(project, replaceOptions)
}
val sink = CollectingMatchResultSink()
Matcher(project, options).findMatches(sink)

val replacer = Replacer(project, replaceOptions)
val changes = readAction {
    sink.matches.filter { it.match?.containingFile?.virtualFile?.isWritable == true }.map { replacer.buildReplacement(it) }
}
println("${sink.matches.size} matches, ${changes.size} can change")
readAction { sink.matches.take(30).mapNotNull { m -> m.match?.let { "${it.containingFile.name}: ${it.text.take(100)}" } } }
    .forEach { println(it) }

if (replace) {
    writeCommandAction(project, "Structural Replace") {
        changes.forEach { replacer.replace(it) }
        PsiDocumentManager.getInstance(project).commitAllDocuments()
    }
    syncDocuments()
    println("replaced ${changes.size}")
}
```

- Do not call `replacer.replaceAll`: it shows a progress dialog, and waits for the thread that your code holds.
- `fillSearchCriteria` a second time on the same options overwrites the search pattern. Set the replacement as shown.
- With Kotlin files, imports are shortened a little later, in the background. For a certain result, set
  `isToShortenFQN = false` and write short names.
- The IDE does not check the result. Compile after (`ide guide build`), and look at `git diff`.
