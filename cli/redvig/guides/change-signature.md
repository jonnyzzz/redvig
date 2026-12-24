<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Change a method signature

Add, remove, reorder, or retype parameters, and update all callers and overrides.

Describe the new parameter list. The first number of `ParameterInfoImpl` is the old position, and -1 is a new parameter, whose
last argument is the value that the callers get.

```kotlin
import com.intellij.psi.JavaPsiFacade
import com.intellij.psi.PsiTypes
import com.intellij.refactoring.changeSignature.ChangeSignatureProcessor
import com.intellij.refactoring.changeSignature.ParameterInfoImpl

val processor = smartReadAction {
    val facade = JavaPsiFacade.getInstance(project)
    val type = facade.findClass("demo.Greeter", projectScope()) ?: error("no such class")
    val method = type.findMethodsByName("greet", false).single()
    val kept = method.parameterList.parameters.mapIndexed { i, p -> ParameterInfoImpl(i, p.name, p.type) }
    val added = ParameterInfoImpl(-1, "times", PsiTypes.intType(), "1")
    ChangeSignatureProcessor(
        project, method, false, null, method.name, method.returnType, (kept + added).toTypedArray(),
    )
}
withContext(Dispatchers.EDT) {
    processor.setPreviewUsages(false)
    processor.run()
}
syncDocuments()
println("done")
```

- **Remove** a parameter: leave it out of the list. **Reorder**: change the order, and keep the old positions.
  **Rename**: another name at the same position.
- **Another type**: `facade.elementFactory.createTypeFromText("java.util.List<String>", method)`.
- **Visibility** is the fourth argument, for example `PsiModifier.PUBLIC`; `null` keeps it. The return type is the sixth.
- The third argument, `true`, keeps the old method and lets it call the new one. Use it for an API that others call.
- Start from the method in the interface or the base class. Then the overrides change too.
- The bodies do not change, except that they get the parameter. Use it yourself, then compile.

For a Kotlin function, the IDE has another processor with a dialog. Edit the declaration, compile, and fix the callers that the
compiler lists; `ide guide navigate` finds them before you start.
