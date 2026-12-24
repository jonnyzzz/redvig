<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Files, documents, and text edits

Read and write files through the IDE, edit many places in one step, and apply a diff.

For reading and for single edits, use `redvig cat`, `redvig rg`, and your own edit tool. Edit through the IDE when you
compute the change from the code, change many files in one step, or go on with the result in the same run.

A file has three views:

- `VirtualFile`: a path and bytes, as the IDE last saw the disk.
- `Document`: the text in memory. It can have changes that are not on the disk yet.
- `PsiFile`: the parsed code of the document.

## Edit several places, all or nothing

Check every place before the first write. A place that occurs twice is a mistake waiting to happen: give it more
context until it is unique.

```kotlin
import com.intellij.openapi.vfs.VfsUtil

val edits = listOf(
    Triple("src/demo/PoliteGreeter.java", "\"!\"", "\".\""),
    Triple("src/demo/Main.java", "\"Hello\"", "\"Good morning\""),
)
val changed = edits.groupBy { it.first }.map { (path, inFile) ->
    val file = findProjectFile(path) ?: error("no file $path")
    val before = readAction { VfsUtil.loadText(file) }
    file to inFile.fold(before) { text, (_, old, new) ->
        val times = text.split(old).size - 1
        check(times == 1) { "$path has $old $times times" }
        text.replace(old, new)
    }
}
writeAction { changed.forEach { (file, text) -> VfsUtil.saveText(file, text) } }
println("changed: " + changed.joinToString { it.first.path })
```

## Create a file

```kotlin
import com.intellij.openapi.vfs.LocalFileSystem
import com.intellij.openapi.vfs.VfsUtil

val base = LocalFileSystem.getInstance().refreshAndFindFileByPath(project.basePath!!)!!
val file = writeAction {
    val directory = VfsUtil.createDirectoryIfMissing(base, "src/demo/text")
    val file = directory.findChild("Text.java") ?: directory.createChildData(null, "Text.java")
    VfsUtil.saveText(file, "package demo.text;\n\npublic class Text {\n}\n")
    file
}
println(file.path)
```

## Tell the IDE about changes from outside

After `git checkout`, a code generator, or a script, the IDE may not know the new files yet. Refresh the directory,
outside of any read action:

```kotlin
import com.intellij.openapi.vfs.LocalFileSystem
import com.intellij.openapi.vfs.VfsUtil

val base = LocalFileSystem.getInstance().refreshAndFindFileByPath(project.basePath!!)!!
VfsUtil.markDirtyAndRefresh(false, true, true, base)
println("refreshed")
```

## Save what is only in memory

Your shell sees the disk, not the documents of the IDE. After a change of a document or of PSI, make both the same:

```kotlin
syncDocuments()
println("saved")
```

## Apply a unified diff

All of it, or nothing. The IDE finds the place of a hunk even when the lines moved, and a hunk that the file already has is
fine. It also creates and deletes files.

```kotlin
val diff = """
--- a/src/demo/Greeter.java
+++ b/src/demo/Greeter.java
@@ -1,5 +1,6 @@
 package demo;
 
 public interface Greeter {
+    /** The greeting for one person. */
     String greet(String name);
 }
"""
applyPatch(diff.trimStart()).forEach { println(it.change, it.path) }
```

When a hunk does not fit, the message names it. Read the file again and make a new diff. `applyPatch(diff, dryRun = true)` only
checks.
