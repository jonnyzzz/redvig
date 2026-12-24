<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Rename

Rename a class, method, field, variable, or file, with all of its usages.

Rename with the IDE, not with search and replace: it changes the overriding methods, the imports, the file of a public class,
and nothing that only has the same name.

```kotlin
import com.intellij.psi.JavaPsiFacade
import com.intellij.refactoring.rename.RenameProcessor
import com.intellij.refactoring.rename.RenamePsiElementProcessor

val newName = "welcome"
val target = smartReadAction {
    val type = JavaPsiFacade.getInstance(project).findClass("demo.Greeter", projectScope()) ?: error("no such class")
    type.findMethodsByName("greet", false).single()
}

val inComments = false
val inText = false       // other text files, such as configuration
val (processor, usages) = smartReadAction {
    val element = RenamePsiElementProcessor.forElement(target).substituteElementToRename(target, null) ?: target
    val processor = RenameProcessor(project, element, newName, inComments, inText)
    processor to processor.findUsages().size
}
println("$usages usages")
withContext(Dispatchers.EDT) {
    processor.setPreviewUsages(false)
    processor.run()
}
syncDocuments()
println("renamed to $newName")
```

- `substituteElementToRename` goes from an overriding method to the one that it overrides. Without it, the interface keeps the
  old name, and the code does not compile.
- To rename what a place in the code refers to, find `target` as in `ide guide navigate`, "Definition". It works for every
  language that the IDE can rename, because `RenameProcessor` is not only for Java.
- For a local variable or a parameter, start from the declaration:
  `PsiTreeUtil.getParentOfType(file.findElementAt(offset), PsiNamedElement::class.java)`.
- A name that is already taken is a conflict, and the IDE shows a dialog for it. Look for the new name first:
  `type.findMethodsByName(newName, true)`.
- With `inText = true` it also changes configuration files and may change too much. Better: rename without it, and check the
  rest with `redvig rg OLD_NAME`.

## Rename a file or a directory

A file that is not a class, or a resource:

```kotlin
import com.intellij.refactoring.rename.RenameProcessor

val file = findProjectPsiFile("README.md") ?: error("no such file")
withContext(Dispatchers.EDT) {
    RenameProcessor(project, file, "GUIDE.md", false, false).run()
}
syncDocuments()
println("done")
```

For a public class of Java, rename the class, and its file follows.
