<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Inline a method or a variable

Replace calls with the body of a method, or a variable with its value.

## Method

```kotlin
import com.intellij.psi.JavaPsiFacade
import com.intellij.refactoring.inline.InlineMethodProcessor

val processor = smartReadAction {
    val type = JavaPsiFacade.getInstance(project).findClass("demo.Main", projectScope()) ?: error("no such class")
    val method = type.findMethodsByName("newGreeter", false).single()
    val onlyOneCall = false
    val inComments = false
    val inText = false
    val deleteMethod = true
    InlineMethodProcessor(project, method, null, null, onlyOneCall, inComments, inText, deleteMethod)
}
withContext(Dispatchers.EDT) {
    processor.setPreviewUsages(false)
    processor.run()
}
syncDocuments()
println("done")
```

- To inline one call only, pass its `PsiJavaCodeReferenceElement` in place of the first `null`, and `onlyOneCall = true`.
- A method that is recursive, or overridden, or that returns from several places, may not fit into its callers. Check with
  `ide guide hierarchy` first, and compile after.

## Local variable

```kotlin
import com.intellij.openapi.command.writeCommandAction
import com.intellij.psi.PsiDocumentManager
import com.intellij.psi.PsiJavaCodeReferenceElement
import com.intellij.psi.PsiLocalVariable
import com.intellij.psi.search.searches.ReferencesSearch
import com.intellij.psi.util.PsiTreeUtil
import com.intellij.psi.util.PsiUtil
import com.intellij.refactoring.util.InlineUtil

val file = findProjectPsiFile("src/demo/PoliteGreeter.java") ?: error("no such file")
val name = "text"
val (variable, usages) = smartReadAction {
    val variable = PsiTreeUtil.findChildrenOfType(file, PsiLocalVariable::class.java).single { it.name == name }
    val usages = ReferencesSearch.search(variable).findAll().map { it.element as PsiJavaCodeReferenceElement }
    check(variable.initializer != null) { "$name has no value" }
    check(usages.none { PsiUtil.isAccessedForWriting(it as com.intellij.psi.PsiExpression) }) { "$name changes later" }
    variable to usages
}
writeCommandAction(project, "Inline Variable") {
    usages.forEach { InlineUtil.inlineVariable(variable, variable.initializer!!, it) }
    variable.delete()
    PsiDocumentManager.getInstance(project).commitAllDocuments()
}
syncDocuments()
println("replaced ${usages.size} usages")
```

A value with a side effect, or an expensive one, now runs once for each usage.
