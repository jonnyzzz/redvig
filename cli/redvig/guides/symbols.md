<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Classes, files, and the outline of a file

Find classes, methods, and files by name, and list what a file or a class declares.

For a file name or a word, `redvig find` and `redvig rg` are faster. Ask the IDE when you need the kind of a symbol, its
signature, or symbols of libraries.

## Classes by a part of the name

```kotlin
import com.intellij.psi.search.PsiShortNamesCache

val part = "greet"
println(smartReadAction {
    val cache = PsiShortNamesCache.getInstance(project)
    val names = cache.allClassNames.filter { it.contains(part, ignoreCase = true) }.sorted()
    names.flatMap { cache.getClassesByName(it, projectScope()).toList() }
        .take(50)
        .joinToString("\n") { "${it.qualifiedName}  ${it.containingFile.virtualFile.path}" }
}.ifEmpty { "no class with $part" })
```

With `allScope()` it also finds the classes of the libraries. `cache.allMethodNames` and `getMethodsByName` do the same for
methods. The cache knows JVM languages; for others, use the outline below or text search.

## The API of a class, without its bodies

This is much shorter than the file, and it works for a class of a library too.

```kotlin
import com.intellij.psi.JavaPsiFacade
import com.intellij.psi.util.PsiFormatUtil
import com.intellij.psi.util.PsiFormatUtilBase.*

println(smartReadAction {
    val type = JavaPsiFacade.getInstance(project).findClass("demo.PoliteGreeter", allScope()) ?: error("no such class")
    val methodOptions = SHOW_MODIFIERS or SHOW_TYPE or SHOW_NAME or SHOW_PARAMETERS or SHOW_THROWS
    buildString {
        appendLine("${type.qualifiedName} : ${type.superTypes.joinToString { it.presentableText }}")
        type.fields.forEach { appendLine("  " + PsiFormatUtil.formatVariable(it, SHOW_MODIFIERS or SHOW_TYPE or SHOW_NAME, com.intellij.psi.PsiSubstitutor.EMPTY)) }
        type.methods.forEach { appendLine("  " + PsiFormatUtil.formatMethod(it, com.intellij.psi.PsiSubstitutor.EMPTY, methodOptions, SHOW_TYPE or SHOW_NAME)) }
    }
})
```

`type.methods` are its own methods, `type.allMethods` includes the inherited ones.

## The outline of any file

This is the Structure view, so it works for every language that the IDE knows.

```kotlin
import com.intellij.ide.structureView.StructureViewTreeElement
import com.intellij.ide.structureView.TreeBasedStructureViewBuilder
import com.intellij.ide.util.treeView.smartTree.TreeElement
import com.intellij.lang.LanguageStructureViewBuilder
import com.intellij.openapi.util.Disposer
import com.intellij.psi.PsiElement

val file = findProjectPsiFile("src/demo/PoliteGreeter.java") ?: error("no such file")
println(smartReadAction {
    val builder = LanguageStructureViewBuilder.getInstance().getStructureViewBuilder(file)
        as? TreeBasedStructureViewBuilder ?: return@smartReadAction "no structure for ${file.language.displayName}"
    val document = file.viewProvider.document!!
    val model = builder.createStructureViewModel(null)
    try {
        buildString {
            fun print(element: TreeElement, depth: Int) {
                val psi = (element as? StructureViewTreeElement)?.value as? PsiElement
                val line = psi?.let { document.getLineNumber(it.textOffset) + 1 }
                appendLine("  ".repeat(depth) + element.presentation.presentableText + " :$line")
                element.children.forEach { print(it, depth + 1) }
            }
            print(model.root, 0)
        }
    } finally {
        Disposer.dispose(model)
    }
})
```

## Files by name

```kotlin
import com.intellij.psi.search.FilenameIndex

println(smartReadAction {
    FilenameIndex.getVirtualFilesByName("Greeter.java", projectScope()).joinToString("\n") { it.path }
})
```
