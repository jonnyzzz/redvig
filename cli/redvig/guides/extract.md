<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Extract a method, a variable, or an interface

Turn a piece of Java code into a method, name an expression, and get an interface from a class.

## Method

Select whole statements by their text. The IDE finds the parameters and the return value.

```kotlin
import com.intellij.codeInsight.CodeInsightUtil
import com.intellij.openapi.fileEditor.FileEditorManager
import com.intellij.openapi.fileEditor.OpenFileDescriptor
import com.intellij.refactoring.extractMethod.ExtractMethodHandler
import com.intellij.refactoring.extractMethod.ExtractMethodProcessor

val file = findProjectPsiFile("src/demo/PoliteGreeter.java") ?: error("no such file")
val first = "String text ="       // the start of the first statement
val last = "+ name;"              // the end of the last statement
val methodName = "join"

val elements = smartReadAction {
    val start = file.text.indexOf(first)
    val end = file.text.indexOf(last, start) + last.length
    check(start >= 0 && end > start) { "the statements are not there" }
    CodeInsightUtil.findStatementsInRange(file, start, end)
}
check(elements.isNotEmpty()) { "this range is not a list of whole statements" }
withContext(Dispatchers.EDT) {
    val editor = FileEditorManager.getInstance(project).openTextEditor(OpenFileDescriptor(project, file.virtualFile), false)!!
    val processor = ExtractMethodProcessor(project, editor, elements, null, "Extract Method", methodName, null)
    processor.setShowErrorDialogs(false)
    check(processor.prepare()) { "these statements cannot become a method" }
    processor.prepareVariablesAndName()
    processor.prepareNullability()
    processor.setMethodName(methodName)
    ExtractMethodHandler.extractMethod(project, processor)
}
syncDocuments()
println(readAction { file.text })
```

Statements that return a value in some branches only, or that change two variables used later, cannot become one method.

## Variable

```kotlin
import com.intellij.openapi.command.writeCommandAction
import com.intellij.psi.JavaPsiFacade
import com.intellij.psi.PsiDocumentManager
import com.intellij.psi.PsiExpression
import com.intellij.psi.PsiStatement
import com.intellij.psi.codeStyle.CodeStyleManager
import com.intellij.psi.util.PsiTreeUtil

val file = findProjectPsiFile("src/demo/PoliteGreeter.java") ?: error("no such file")
val code = "text + \"!\""
val name = "result"

val expression = smartReadAction {
    val start = file.text.indexOf(code)
    check(start >= 0) { "no '$code' in the file" }
    PsiTreeUtil.findElementOfClassAtRange(file, start, start + code.length, PsiExpression::class.java)
} ?: error("'$code' is not one expression")
writeCommandAction(project, "Introduce Variable") {
    val statement = PsiTreeUtil.getParentOfType(expression, PsiStatement::class.java)!!
    val factory = JavaPsiFacade.getElementFactory(project)
    val variable = factory.createVariableDeclarationStatement(name, expression.type!!, expression)
    expression.replace(factory.createExpressionFromText(name, expression))
    CodeStyleManager.getInstance(project).reformat(statement.parent.addBefore(variable, statement))
    PsiDocumentManager.getInstance(project).commitAllDocuments()
}
syncDocuments()
println(readAction { file.text })
```

The new variable comes right before the statement. That is wrong for an expression in the condition of a loop, and for one in
`a && b` that must not run always.

## Interface

Create the interface, let the class implement it, and pull the public methods up as abstract ones:

```kotlin
import com.intellij.openapi.command.writeCommandAction
import com.intellij.psi.JavaDirectoryService
import com.intellij.psi.JavaPsiFacade
import com.intellij.psi.PsiModifier
import com.intellij.refactoring.memberPullUp.PullUpProcessor
import com.intellij.refactoring.util.DocCommentPolicy
import com.intellij.refactoring.util.classMembers.MemberInfo

val interfaceName = "Welcome"
val facade = JavaPsiFacade.getInstance(project)
val (type, members) = smartReadAction {
    val type = facade.findClass("demo.PoliteGreeter", projectScope()) ?: error("no such class")
    type to type.methods
        .filter { !it.isConstructor && it.hasModifierProperty(PsiModifier.PUBLIC) && !it.hasModifierProperty(PsiModifier.STATIC) }
        .filter { it.findSuperMethods().isEmpty() }
        .map { method -> MemberInfo(method).apply { isChecked = true; isToAbstract = true } }
}
check(members.isNotEmpty()) { "no public methods of its own" }
val extracted = writeCommandAction(project, "Extract Interface") {
    val created = JavaDirectoryService.getInstance().createInterface(type.containingFile.containingDirectory, interfaceName)
    type.implementsList!!.add(facade.elementFactory.createClassReferenceElement(created))
    created
}
withContext(Dispatchers.EDT) {
    PullUpProcessor(type, extracted, members.toTypedArray(), DocCommentPolicy(DocCommentPolicy.COPY)).run()
}
syncDocuments()
println(readAction { extracted.text })
```

The callers still use the class; change the types where you need it. `ExtractInterfaceProcessor` of the IDE does something else: it
gives the class the new name, and the interface the old one.
