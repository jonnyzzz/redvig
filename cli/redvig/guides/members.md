<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Pull members up, push them down

Move methods and fields between a class and its base class or subclasses.

## Pull up, to the base class or interface

```kotlin
import com.intellij.psi.JavaPsiFacade
import com.intellij.refactoring.memberPullUp.PullUpProcessor
import com.intellij.refactoring.util.DocCommentPolicy
import com.intellij.refactoring.util.classMembers.MemberInfo

val processor = smartReadAction {
    val facade = JavaPsiFacade.getInstance(project)
    val from = facade.findClass("demo.PoliteGreeter", projectScope()) ?: error("no such class")
    val to = facade.findClass("demo.Greeter", projectScope()) ?: error("no such base class")
    val members = from.findMethodsByName("getPrefix", false).map { MemberInfo(it).apply { isToAbstract = to.isInterface } }
    check(members.isNotEmpty()) { "no such member" }
    PullUpProcessor(from, to, members.toTypedArray(), DocCommentPolicy(DocCommentPolicy.MOVE))
}
withContext(Dispatchers.EDT) {
    processor.setPreviewUsages(false)
    processor.run()
}
syncDocuments()
println("done")
```

With `isToAbstract`, the base type gets only the declaration, and the class keeps the body. Without it, the body moves, and
everything it uses must be visible there. Add the fields that it needs to `members`.

## Push down, to the subclasses

```kotlin
import com.intellij.psi.JavaPsiFacade
import com.intellij.psi.PsiClass
import com.intellij.psi.PsiMember
import com.intellij.refactoring.memberPushDown.PushDownProcessor
import com.intellij.refactoring.util.DocCommentPolicy
import com.intellij.refactoring.util.classMembers.MemberInfo

val processor = smartReadAction {
    val from = JavaPsiFacade.getInstance(project).findClass("demo.Greeter", projectScope()) ?: error("no such class")
    val members = from.findMethodsByName("greet", false).map { MemberInfo(it) }
    check(members.isNotEmpty()) { "no such member" }
    PushDownProcessor<MemberInfo, PsiMember, PsiClass>(from, members, DocCommentPolicy(DocCommentPolicy.MOVE), false)
}
withContext(Dispatchers.EDT) {
    processor.setPreviewUsages(false)
    processor.run()
}
syncDocuments()
println("done")
```

Callers that use the base type do not compile after a push down. Look at the usages first (`ide guide navigate`), and compile
after.
