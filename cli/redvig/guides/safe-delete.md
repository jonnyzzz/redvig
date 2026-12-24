<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Safe delete

Delete a class, method, field, or parameter only when nothing uses it.

```kotlin
import com.intellij.psi.JavaPsiFacade
import com.intellij.psi.search.searches.ReferencesSearch
import com.intellij.refactoring.safeDelete.SafeDeleteProcessor

val target = smartReadAction {
    val type = JavaPsiFacade.getInstance(project).findClass("demo.PoliteGreeter", projectScope()) ?: error("no such class")
    type.findFieldByName("unused", false) ?: error("no such field")
}
val usages = smartReadAction {
    ReferencesSearch.search(target, projectScope()).findAll().map { "${it.element.containingFile.name}: ${it.element.parent.text.take(80)}" }
}
if (usages.isNotEmpty()) {
    println("${usages.size} usages, nothing deleted")
    usages.take(20).forEach { println("  $it") }
    return
}
withContext(Dispatchers.EDT) {
    SafeDeleteProcessor.createInstance(project, null, arrayOf(target), false, false).run()
}
syncDocuments()
println("deleted")
```

- Check the usages yourself, as here. With usages the IDE opens a dialog, and the run waits for an answer.
- For a method, `OverridingMethodsSearch` too (`ide guide hierarchy`).
- The IDE does not see reflection, serialized names, templates, and most configuration files. Look for the name with
  `redvig rg` before you delete something public.
- To drop a parameter, prefer `ide guide change-signature`.
