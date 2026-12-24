<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Move classes, files, and packages

Move code to another package or directory, and update imports and references.

## Move classes to another package

```kotlin
import com.intellij.psi.JavaPsiFacade
import com.intellij.psi.PsiManager
import com.intellij.refactoring.PackageWrapper
import com.intellij.refactoring.move.moveClassesOrPackages.AutocreatingSingleSourceRootMoveDestination
import com.intellij.refactoring.move.moveClassesOrPackages.MoveClassesOrPackagesProcessor
import com.intellij.openapi.roots.ProjectFileIndex

val classes = listOf("demo.PoliteGreeter")
val newPackage = "demo.polite"

val processor = smartReadAction {
    val elements = classes.map {
        JavaPsiFacade.getInstance(project).findClass(it, projectScope()) ?: error("no class $it")
    }
    val file = elements.first().containingFile.virtualFile
    val root = ProjectFileIndex.getInstance(project).getSourceRootForFile(file) ?: error("not in a source root")
    val target = AutocreatingSingleSourceRootMoveDestination(PackageWrapper(PsiManager.getInstance(project), newPackage), root)
    MoveClassesOrPackagesProcessor(project, elements.toTypedArray(), target, false, false, null)
}
withContext(Dispatchers.EDT) {
    processor.setPreviewUsages(false)
    processor.run()
}
syncDocuments()
println("moved to $newPackage")
```

- To move a whole package, put `JavaPsiFacade.getInstance(project).findPackage("demo.old")!!` in place of the classes.
- The two `false` are "search in comments and strings" and "search in other text files". A Spring XML file or a logger
  configuration may name the class: turn the second one on, or check with `redvig rg`.
- A member that is not public can become invisible for its old neighbours. Compile after the move.

## Move files

For other files, and for Kotlin files whose package follows the directory:

```kotlin
import com.intellij.openapi.vfs.VfsUtil
import com.intellij.psi.PsiManager
import com.intellij.refactoring.move.moveFilesOrDirectories.MoveFilesOrDirectoriesProcessor

val file = findProjectPsiFile("README.md") ?: error("no such file")
val base = findFile(project.basePath!!) ?: error("no project directory")
val directory = writeAction { VfsUtil.createDirectoryIfMissing(base, "docs") }
val target = readAction { PsiManager.getInstance(project).findDirectory(directory) } ?: error("not a directory")
withContext(Dispatchers.EDT) {
    MoveFilesOrDirectoriesProcessor(project, arrayOf(file), target, true, false, false, null, null).run()
}
syncDocuments()
println("moved to ${directory.path}")
```

The first flag updates references to the file. `git mv` in your shell does not do that.
