<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Modules, dependencies, and SDKs

List modules, source roots, libraries, and SDKs, and find the module of a file or the jar of a class.

## Modules and what they depend on

```kotlin
import com.intellij.openapi.module.ModuleManager
import com.intellij.openapi.roots.ModuleRootManager
import com.intellij.openapi.roots.ProjectRootManager

println(readAction {
    buildString {
        appendLine("SDK: ${ProjectRootManager.getInstance(project).projectSdk?.name}")
        for (module in ModuleManager.getInstance(project).modules.sortedBy { it.name }.take(50)) {
            val roots = ModuleRootManager.getInstance(module)
            appendLine("${module.name}  SDK ${roots.sdk?.name}")
            roots.getSourceRoots(false).forEach { appendLine("  source ${it.path}") }
            roots.getSourceRoots(true).filter { it !in roots.getSourceRoots(false) }.forEach { appendLine("  test   ${it.path}") }
            roots.dependencies.forEach { appendLine("  module ${it.name}") }
            roots.orderEntries().librariesOnly().classes().roots.take(30).forEach { appendLine("  jar    ${it.name}") }
        }
    }
})
```

## Where a file belongs

```kotlin
import com.intellij.openapi.roots.ProjectFileIndex

val file = findProjectFile("src/demo/Main.java") ?: error("no such file")
println(readAction {
    val index = ProjectFileIndex.getInstance(project)
    "module ${index.getModuleForFile(file)?.name}, source ${index.isInSourceContent(file)}, " +
        "test ${index.isInTestSourceContent(file)}, library ${index.isInLibrary(file)}, excluded ${index.isExcluded(file)}"
})
```

A file outside all modules has no resolved code: its inspections and usages are not reliable.

## Which jar a class comes from

```kotlin
import com.intellij.psi.JavaPsiFacade

println(smartReadAction {
    JavaPsiFacade.getInstance(project).findClasses("java.util.List", allScope())
        .joinToString("\n") { it.containingFile.virtualFile.path }.ifEmpty { "not on the classpath" }
})
```

Two results mean two versions on the classpath.

## The project has no SDK

Without an SDK, `String` and `java.util.List` do not resolve, and nothing compiles. For a Maven or Gradle project, import
it again first (`ide guide maven`, `ide guide gradle`).

Else the user must choose the JDK, because it is a setting of the IDE. Find out which version the project needs, and ask the user
to open File | Project Structure | Project, and to set SDK to it. Then run `awaitConfiguration()`, and check again.
