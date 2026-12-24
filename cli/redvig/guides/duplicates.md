<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Duplicated code

Find copied code in a project, with file and line ranges.

The inspection `DuplicatedCode` finds duplicates in most languages. Not every IDE has its plugin loaded: without it, this code does
not compile, and the second example is the way.

```kotlin skip: the plugin of this inspection belongs to the Ultimate subscription, and is not always loaded
import com.intellij.codeInspection.InspectionEngine
import com.intellij.codeInspection.ex.LocalInspectionToolWrapper
import com.intellij.openapi.progress.EmptyProgressIndicator
import com.intellij.psi.PsiManager
import com.jetbrains.clones.DuplicateInspection
import com.jetbrains.clones.DuplicateProblemDescriptor
import com.jetbrains.clones.structures.TextFragment

fun TextFragment.place() = "${file.path}:${lines.first + 1}-${lines.last + 1}"

val files = findProjectFiles("src/**/*.{java,kt}")
val tool = LocalInspectionToolWrapper(DuplicateInspection())
val groups = linkedSetOf<List<String>>()   // each group comes once for each of its files
for (file in files) {
    groups += smartReadAction {
        val psi = PsiManager.getInstance(project).findFile(file) ?: return@smartReadAction emptyList()
        InspectionEngine.inspectEx(
            listOf(tool), psi, psi.textRange, psi.textRange, false, false, true, EmptyProgressIndicator(),
        ) { _, _ -> true }.values.flatten().filterIsInstance<DuplicateProblemDescriptor>()
            .map { p -> (p.textClone.duplicates + p.textClone.main).map { it.place() }.distinct().sorted() }
    }
}
println("${groups.size} groups in ${files.size} files")
groups.take(20).forEach { println(it.joinToString("\n  ")) }
```

It ignores short pieces; the limit is in Settings | Editor | Duplicates.

To find methods that are equal except for their name, compare the bodies. That also finds short ones:

```kotlin
import com.intellij.psi.PsiManager
import org.jetbrains.uast.UFile
import org.jetbrains.uast.UMethod
import org.jetbrains.uast.toUElementOfType
import org.jetbrains.uast.visitor.AbstractUastVisitor

val shortest = 60
val byBody = mutableMapOf<String, MutableList<String>>()
for (file in findProjectFiles("src/**/*.{java,kt}")) {
    val bodies = readAction {
        val found = mutableListOf<Pair<String, String>>()
        PsiManager.getInstance(project).findFile(file)?.toUElementOfType<UFile>()?.accept(object : AbstractUastVisitor() {
            override fun visitMethod(node: UMethod): Boolean {
                val body = node.uastBody?.sourcePsi?.text?.replace(Regex("\\s+"), " ")
                if (body != null && body.length >= shortest) found += body to "${file.path} ${node.name}"
                return false
            }
        })
        found
    }
    bodies.forEach { (body, place) -> byBody.getOrPut(body) { mutableListOf() } += place }
}
val groups = byBody.values.filter { it.size > 1 }
println("${groups.size} groups")
groups.take(20).forEach { println(it.joinToString("\n  ")) }
```

To replace copies with one method, extract it (`ide guide extract`), then change the copies with
`ide guide structural-replace` or by hand.
