<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Definitions, usages, and types

Go to a definition, find all usages of a symbol, and read types and documentation at a place in the code.

The examples find a place by its text, not by line and column, so they still work after an edit. An editor counts lines
and columns from 1; the API counts from 0. With a line and a column, use
`document.getLineStartOffset(line - 1) + column - 1`.

## Definition

```kotlin
import com.intellij.psi.PsiNamedElement

val file = findProjectPsiFile("src/demo/Main.java") ?: error("no such file")
val anchor = "greet("

val text = smartReadAction {
    val offset = file.text.indexOf(anchor)
    check(offset >= 0) { "no '$anchor' in the file" }
    val target = file.findReferenceAt(offset)?.resolve() ?: return@smartReadAction "it does not resolve"
    val source = target.navigationElement   // the source of a library class, when it is attached
    val document = source.containingFile?.viewProvider?.document
    val line = document?.getLineNumber(source.textOffset)?.plus(1)
    "${(target as? PsiNamedElement)?.name} at ${source.containingFile?.virtualFile?.path}:$line\n" +
        source.text.lineSequence().take(20).joinToString("\n")
}
println(text)
```

"It does not resolve" also means that the code has an error there, or that the project is not imported.

## Usages

```kotlin
import com.intellij.psi.JavaPsiFacade
import com.intellij.psi.PsiNameIdentifierOwner
import com.intellij.psi.search.searches.ReferencesSearch
import com.intellij.psi.util.PsiTreeUtil

val rows = smartReadAction {
    val type = JavaPsiFacade.getInstance(project).findClass("demo.Greeter", projectScope()) ?: error("no such class")
    val target = type.findMethodsByName("greet", false).single()
    ReferencesSearch.search(target, projectScope()).findAll().map { reference ->
        val element = reference.element
        val document = element.containingFile.viewProvider.document!!
        val line = document.getLineNumber(element.textRange.startOffset)
        val from = PsiTreeUtil.getParentOfType(element, PsiNameIdentifierOwner::class.java)?.name
        val code = document.charsSequence.subSequence(document.getLineStartOffset(line), document.getLineEndOffset(line))
        "${element.containingFile.virtualFile.path}:${line + 1} in $from: ${code.trim()}"
    }
}
println("${rows.size} usages")
rows.sorted().take(100).forEach { println(it) }
```

- For a usage in the code instead of a class name, take `target` from the example above.
- `ReferencesSearch` finds the calls of one method. Calls through the interface or an overriding method belong to that
  method: search for `method.findDeepestSuperMethods()` too, or see `ide guide hierarchy`.
- In a large project, search one module: `GlobalSearchScope.moduleWithDependentsScope(module)`.
- Text in strings, scripts, and documentation is not a reference. Check these with `redvig rg`.

## Type and documentation, Java

```kotlin
import com.intellij.psi.PsiCallExpression
import com.intellij.psi.PsiExpression
import com.intellij.psi.util.PsiTreeUtil

val file = findProjectPsiFile("src/demo/Main.java") ?: error("no such file")
val anchor = "greet("

println(smartReadAction {
    val expression = PsiTreeUtil.getParentOfType(file.findElementAt(file.text.indexOf(anchor)), PsiExpression::class.java)!!
    val call = PsiTreeUtil.getParentOfType(expression, PsiCallExpression::class.java, false)
    val method = call?.resolveMethod()
    listOfNotNull(
        "type: ${(call ?: expression).type?.canonicalText}",
        method?.let { m -> "method: ${m.containingClass?.qualifiedName}.${m.name}" },
        method?.parameterList?.parameters?.joinToString(prefix = "parameters: ") { "${it.type.presentableText} ${it.name}" },
        method?.docComment?.text,
    ).joinToString("\n")
})
```

## Type, Kotlin

```kotlin
import com.intellij.psi.util.PsiTreeUtil
import org.jetbrains.kotlin.analysis.api.analyze
import org.jetbrains.kotlin.psi.KtFile
import org.jetbrains.kotlin.psi.KtProperty

val path = "src/demo/Sample.kt"
val file = findProjectPsiFile(path) as? KtFile ?: error("no Kotlin file $path")
println(smartReadAction {
    PsiTreeUtil.findChildrenOfType(file, KtProperty::class.java).joinToString("\n") { property ->
        analyze(property) { "${property.name}: ${property.returnType}" }
    }
})
```

Kotlin code resolves only on a background thread, so never inside `withContext(Dispatchers.EDT)`.
