<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Format code and optimize imports

Reformat files with the style of the project, and remove unused imports.

```kotlin
import com.intellij.lang.LanguageImportStatements
import com.intellij.openapi.command.writeCommandAction
import com.intellij.psi.PsiDocumentManager
import com.intellij.psi.codeStyle.CodeStyleManager

val paths = listOf("src/demo/PoliteGreeter.java", "src/demo/Main.java")
for (path in paths) {
    val file = findProjectPsiFile(path) ?: error("no file $path")
    val (before, optimizers) = smartReadAction { file.text to LanguageImportStatements.INSTANCE.forFile(file) }
    // Finds what to change in a read action. The result makes the change.
    val changes = smartReadAction { optimizers.filter { it.supports(file) }.map { it.processFile(file) } }
    writeCommandAction(project, "Reformat") {
        changes.forEach { it.run() }
        PsiDocumentManager.getInstance(project).commitAllDocuments()
        CodeStyleManager.getInstance(project).reformat(file)
        PsiDocumentManager.getInstance(project).commitAllDocuments()
    }
    println(path, if (readAction { file.text } == before) "no change" else "changed")
}
syncDocuments()
```

- The style comes from the project's settings and `.editorconfig`. If the project has its own formatter, such as Spotless, ktlint,
  or Prettier, run that one in your shell instead.
- Reformat only the lines that you changed, so that the diff stays small:
  `CodeStyleManager.getInstance(project).reformatText(file, startOffset, endOffset)`.
- Do not optimize imports in a file that has unresolved names: the IDE cannot know which imports are needed.
