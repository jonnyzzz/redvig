<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Generate and insert Java code

Add methods and fields to a class, implement an interface, and create a constructor, getters, or setters.

For a plain edit, your own edit tool is enough. Generate code when the right signature, the imports, or the place in the class
matter.

## Add a method

```kotlin
import com.intellij.openapi.command.writeCommandAction
import com.intellij.psi.JavaPsiFacade
import com.intellij.psi.PsiDocumentManager
import com.intellij.psi.codeStyle.CodeStyleManager
import com.intellij.psi.codeStyle.JavaCodeStyleManager

val code = """
    public java.util.List<String> greetAll(java.util.List<String> names) {
        return names.stream().map(this::greet).toList();
    }
""".trimIndent()
val type = smartReadAction {
    JavaPsiFacade.getInstance(project).findClass("demo.PoliteGreeter", projectScope()) ?: error("no such class")
}
writeCommandAction(project, "Add Method") {
    val method = JavaPsiFacade.getElementFactory(project).createMethodFromText(code, type)
    val added = JavaCodeStyleManager.getInstance(project).shortenClassReferences(type.add(method))
    CodeStyleManager.getInstance(project).reformat(added)
    PsiDocumentManager.getInstance(project).commitAllDocuments()
}
syncDocuments()
println(readAction { type.text })
```

Write class names in full. `shortenClassReferences` turns them into imports. The factory also has `createFieldFromText`,
`createStatementFromText`, `createExpressionFromText`, and `createAnnotationFromText`.

## Implement an interface, or override a method

```kotlin
import com.intellij.codeInsight.generation.GenerateMembersUtil
import com.intellij.codeInsight.generation.OverrideImplementExploreUtil
import com.intellij.codeInsight.generation.OverrideImplementUtil
import com.intellij.openapi.command.writeCommandAction
import com.intellij.psi.JavaPsiFacade
import com.intellij.psi.PsiDocumentManager
import com.intellij.psi.PsiMethod

val only: Set<String>? = null   // the names, or null for all missing methods
val (type, missing) = smartReadAction {
    val type = JavaPsiFacade.getInstance(project).findClass("demo.PoliteGreeter", projectScope()) ?: error("no such class")
    type to OverrideImplementExploreUtil.getMethodsToOverrideImplement(type, true)
        .mapNotNull { it.element as? PsiMethod }.filter { only == null || it.name in only }
}
println("missing: " + readAction { missing.map { it.name } })
if (missing.isNotEmpty()) {
    writeCommandAction(project, "Implement Methods") {
        val members = missing.flatMap { OverrideImplementUtil.overrideOrImplementMethod(type, it, false) }
        GenerateMembersUtil.insertMembersAtOffset(type.containingFile, type.rBrace!!.textOffset, OverrideImplementUtil.convert2GenerationInfos(members))
        PsiDocumentManager.getInstance(project).commitAllDocuments()
    }
    syncDocuments()
}
```

With `false` in place of `true`, it lists the methods that have a body and can be overridden. Choose with `only`.

## Constructor, getters, and setters

```kotlin
import com.intellij.codeInsight.generation.GenerateConstructorHandler
import com.intellij.codeInsight.generation.GenerateMembersUtil
import com.intellij.openapi.command.writeCommandAction
import com.intellij.psi.JavaPsiFacade
import com.intellij.psi.PsiDocumentManager
import com.intellij.psi.PsiField

val fieldNames = listOf("prefix")
val (type, fields) = smartReadAction {
    val type = JavaPsiFacade.getInstance(project).findClass("demo.PoliteGreeter", projectScope()) ?: error("no such class")
    type to fieldNames.map { type.findFieldByName(it, false) ?: error("no field $it") }
}
writeCommandAction(project, "Generate Members") {
    if (type.constructors.isEmpty()) {
        type.add(GenerateConstructorHandler.generateConstructorPrototype(type, null, false, fields.toTypedArray<PsiField>()))
    }
    for (field in fields) {
        val getter = GenerateMembersUtil.generateGetterPrototype(field)
        if (type.findMethodBySignature(getter, false) == null) type.add(getter)
    }
    PsiDocumentManager.getInstance(project).commitAllDocuments()
}
syncDocuments()
println(readAction { type.text })
```

`generateSetterPrototype` makes a setter. For a class that only holds data, a record is shorter.
