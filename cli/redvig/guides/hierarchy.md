<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Implementations, overrides, and callers

Find subclasses and implementations of a type, overrides of a method, and who calls it.

## Subclasses and overrides

```kotlin
import com.intellij.psi.JavaPsiFacade
import com.intellij.psi.search.searches.ClassInheritorsSearch
import com.intellij.psi.search.searches.OverridingMethodsSearch

println(smartReadAction {
    val type = JavaPsiFacade.getInstance(project).findClass("demo.Greeter", allScope()) ?: error("no such class")
    val subclasses = ClassInheritorsSearch.search(type, projectScope(), true).findAll()
    buildString {
        appendLine("${subclasses.size} subclasses of ${type.qualifiedName}")
        subclasses.take(50).forEach { appendLine("  ${it.qualifiedName ?: "anonymous in ${it.containingFile.name}"}") }
        for (method in type.findMethodsByName("greet", false)) {
            val overrides = OverridingMethodsSearch.search(method, projectScope(), true).findAll()
            appendLine("${overrides.size} overrides of ${method.name}")
            overrides.take(50).forEach { appendLine("  ${it.containingClass?.qualifiedName}") }
        }
    }
})
```

- Look up the base type in `allScope()`, so that it can be a class of a library, and search in `projectScope()`.
- Lambdas are not subclasses. For a functional interface, also use `FunctionalExpressionSearch.search(type, scope)`.
- These searches cover Java and Kotlin together: a Kotlin class appears as its Java view, and
  `element.navigationElement` is the Kotlin code.

## Callers, several levels up

```kotlin
import com.intellij.psi.JavaPsiFacade
import com.intellij.psi.PsiMethod
import com.intellij.psi.search.searches.MethodReferencesSearch
import org.jetbrains.uast.UMethod
import org.jetbrains.uast.getUastParentOfType

val depth = 3
println(smartReadAction {
    val type = JavaPsiFacade.getInstance(project).findClass("demo.PoliteGreeter", projectScope()) ?: error("no such class")
    val seen = mutableSetOf<PsiMethod>()
    buildString {
        fun callers(method: PsiMethod, level: Int) {
            appendLine("  ".repeat(level) + "${method.containingClass?.qualifiedName}.${method.name}")
            if (level == depth || !seen.add(method)) return
            // A caller often knows only the interface.
            (method.findDeepestSuperMethods().toList() + method)
                .flatMap { MethodReferencesSearch.search(it, projectScope(), true).findAll() }
                .mapNotNull { it.element.getUastParentOfType<UMethod>()?.javaPsi }
                .distinct()
                .forEach { callers(it, level + 1) }
        }
        type.findMethodsByName("greet", false).forEach { callers(it, 0) }
    }
})
```

A call from a field initializer or from the top level of a Kotlin file has no method around it, and is not in this list.
`ide guide navigate` shows every usage with its line.

## Other languages

`ReferencesSearch` and `DefinitionsScopedSearch` work for every language of the IDE. The second is what "Go to
Implementation" uses:

```kotlin
import com.intellij.psi.PsiNameIdentifierOwner
import com.intellij.psi.search.searches.DefinitionsScopedSearch
import com.intellij.psi.util.PsiTreeUtil

val file = findProjectPsiFile("src/demo/Greeter.java") ?: error("no such file")
println(smartReadAction {
    val target = PsiTreeUtil.getParentOfType(file.findElementAt(file.text.indexOf("greet(")), PsiNameIdentifierOwner::class.java)!!
    DefinitionsScopedSearch.search(target, projectScope()).findAll().joinToString("\n") {
        "${it.containingFile.virtualFile.path}:${it.containingFile.viewProvider.document!!.getLineNumber(it.textOffset) + 1}"
    }
})
```
