<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Rider, PyCharm, WebStorm, GoLand, and others

What works in every JetBrains IDE, what does not, and how to find the way for its language.

All of them share one platform. Each has its own languages, and lacks those of the others.

| Works everywhere | Needs the Java plugin: IntelliJ IDEA, Android Studio |
|---|---|
| Files, documents, PSI trees (`ide guide files`) | `JavaPsiFacade`, `PsiClass`, `PsiMethod`, `PsiShortNamesCache` |
| `ReferencesSearch`, `DefinitionsScopedSearch` (`ide guide navigate`) | `ClassInheritorsSearch`, `OverridingMethodsSearch` |
| `RenameProcessor`, `MoveFilesOrDirectoriesProcessor` | Change signature, extract, inline, move class |
| Inspections, formatting, intentions, actions | `CompilerManager`, `JUnitConfiguration` |
| Run configurations, test results, debugger sessions, breakpoints | Attach to a JVM |

In another IDE, start from a place in a file rather than from a class name: `file.findReferenceAt(offset)?.resolve()`, or the nearest
`PsiNamedElement` around `file.findElementAt(offset)`. A pattern from the Java guides that says `unresolved reference` for `com.intellij.psi.PsiClass` does not
apply there.

Which languages does this IDE know, and which run configurations?

```kotlin
import com.intellij.execution.configurations.ConfigurationType
import com.intellij.lang.Language
import com.intellij.openapi.application.ApplicationInfo

println(ApplicationInfo.getInstance().fullApplicationName)
println("languages: " + Language.getRegisteredLanguages().map { it.displayName }.filter { it.isNotEmpty() }.distinct().sorted())
println("configurations: " + ConfigurationType.CONFIGURATION_TYPE_EP.extensionList.map { it.displayName }.sorted())
```

WebStorm, PyCharm, GoLand, and Rider have no Kotlin compiler of their own. redvig uses the one of an IntelliJ IDEA on the same machine, or the
one that `REDVIG_KOTLINC` names.

## PyCharm

```kotlin skip: the smoke IDE has no Python plugin
import com.jetbrains.python.psi.stubs.PyClassNameIndex

println(smartReadAction {
    PyClassNameIndex.find("Greeter", project, projectScope()).joinToString("\n") { type ->
        "${type.qualifiedName}: " + type.methods.joinToString { it.name.orEmpty() }
    }
})
```

## Rider

The C# code lives in another process, the ReSharper backend. PSI of a `.cs` file in this process knows tokens only: `resolve()`, the
inspections, and the searches in these guides give nothing for C#. Use the actions of Rider, which ask the backend. Put the caret on the name of a
test first, as in `ide guide actions`:

```kotlin skip: the action exists in Rider only, and runs tests of .NET
import com.intellij.ide.DataManager
import com.intellij.openapi.actionSystem.ActionManager
import com.intellij.openapi.actionSystem.ActionPlaces
import com.intellij.openapi.actionSystem.ActionUiKind
import com.intellij.openapi.actionSystem.AnActionEvent
import com.intellij.openapi.actionSystem.ex.ActionUtil
import com.intellij.openapi.fileEditor.FileEditorManager

val id = "RiderUnitTestRunContextAction"   // or RiderUnitTestDebugContextAction
withContext(Dispatchers.EDT) {
    val editor = FileEditorManager.getInstance(project).selectedTextEditor ?: error("open the test first")
    val action = ActionManager.getInstance().getAction(id) ?: error("no action $id; is this Rider?")
    val context = DataManager.getInstance().getDataContext(editor.contentComponent)
    ActionUtil.performAction(action, AnActionEvent.createEvent(context, null, ActionPlaces.UNKNOWN, ActionUiKind.NONE, null))
}
println("started; the results are in the Unit Tests window")
```

`dotnet test` in your shell gives the same results as text. Breakpoints and debug sessions of Rider work as in `ide guide breakpoints` and
`ide guide debug`, and are set a moment after the call.
