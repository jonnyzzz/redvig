<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Modules, dependencies, and SDKs

List modules, source roots, libraries, and SDKs, find the module of a file, and set the project SDK.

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
it again first (`ide guide maven`, `ide guide gradle`). Else set the JDK that the project needs, not just any:

```kotlin
import com.intellij.openapi.projectRoots.JavaSdk
import com.intellij.openapi.projectRoots.ProjectJdkTable
import com.intellij.openapi.projectRoots.ex.JavaSdkUtil
import com.intellij.openapi.projectRoots.impl.SdkConfigurationUtil

val home = System.getenv("JAVA_HOME") ?: error("set the path of the JDK here")

val type = JavaSdk.getInstance()
check(type.isValidSdkHome(home)) { "no JDK at $home" }
val known = ProjectJdkTable.getInstance().getSdksOfType(type).firstOrNull { it.homePath == home }
withContext(Dispatchers.EDT) {
    val sdk = known ?: SdkConfigurationUtil.createAndAddSDK(home, type) ?: error("the IDE did not take $home")
    writeAction { JavaSdkUtil.applyJdkToProject(project, sdk) }
    println("project SDK: ${sdk.name}")
}
awaitConfiguration()
```
