<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Find the right IntelliJ API

Find a class, its members, a plugin, an action, or an extension of the running IDE.

The IntelliJ API is large, and a name from memory may be old. When the compiler does not find something, look it up in
the running IDE instead of guessing again.

`JavaPsiFacade` and the searches see **your project** and its libraries, not the IDE. For the IDE's own classes, use the
examples here, or search the source at https://github.com/JetBrains/intellij-community.

## The package of a class

```kotlin
import com.intellij.ide.plugins.PluginManagerCore
import com.intellij.util.lang.UrlClassLoader
import java.util.zip.ZipFile

val name = "RenameProcessor"

val jars = (PluginManagerCore.loadedPlugins.map { it.pluginClassLoader } + project.javaClass.classLoader)
    .filterIsInstance<UrlClassLoader>().flatMap { it.files }.distinct().filter { it.toString().endsWith(".jar") }
val found = sortedSetOf<String>()
for (jar in jars) {
    val names = runCatching { ZipFile(jar.toFile()).use { zip -> zip.entries().asSequence().map { it.name }.toList() } }
    names.getOrDefault(emptyList())
        .filter { it.endsWith("/$name.class") }
        .mapTo(found) { it.removeSuffix(".class").replace('/', '.') }
}
println(found.joinToString("\n").ifEmpty { "no class $name in ${jars.size} jars" })
```

## The members of a class

```kotlin
val type = com.intellij.refactoring.rename.RenameProcessor::class.java

type.constructors.forEach { println(it.toGenericString()) }
type.methods.filter { it.declaringClass == type }.sortedBy { it.name }.forEach { println(it.toGenericString()) }
```

## The plugins

A class of a plugin is there only when the plugin is loaded. All loaded plugins are on the compile classpath, so import
their classes as usual.

```kotlin
import com.intellij.ide.plugins.PluginManagerCore
import com.intellij.openapi.application.ApplicationInfo

println(ApplicationInfo.getInstance().fullApplicationName, ApplicationInfo.getInstance().build)
PluginManagerCore.loadedPlugins.sortedBy { it.name }.forEach { println(it.pluginId.idString, it.version, "-", it.name) }
```

## Actions by name

What the user reads in a menu has an ID, and its class shows how the IDE does it. `ide guide actions` runs one.

```kotlin
import com.intellij.openapi.actionSystem.ActionManager

val word = "duplicate"
val manager = ActionManager.getInstance()
manager.getActionIdList("").sorted().forEach { id ->
    val text = manager.getActionOrStub(id)?.templatePresentation?.text.orEmpty()
    if (word in text.lowercase() || word in id.lowercase()) println(id, "-", text)
}
```

## Look at an unknown object

```kotlin
import com.intellij.openapi.util.text.StringUtil
import com.intellij.psi.util.PsiUtilCore

val file = findProjectPsiFile("src/demo/PoliteGreeter.java") ?: error("no such file")
val tree = readAction {
    val start = file.findElementAt(file.text.indexOf("greet("))!!
    generateSequence(start) { it.parent }.takeWhile { it != file }.map { element ->
        val text = StringUtil.shortenTextWithEllipsis(element.text.replace('\n', ' '), 60, 0)
        "${element.javaClass.simpleName} ${PsiUtilCore.getElementType(element)}: $text"
    }.toList()
}
println(tree.joinToString("\n"))
```

## Rules

- Use reflection to look, not in the code that does the work. Once you know the class, import it.
- Do not open private members with `setAccessible`. The next version of the IDE has other ones.
- `@ApiStatus.Internal` or `Impl` in a name: it works in this IDE, and may not in the next.
