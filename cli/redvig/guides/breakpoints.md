<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Breakpoints

Set, list, and remove breakpoints: on a line, in a lambda, with a condition, or on an exception.

Lines count from 0 in this API and from 1 in an editor. The examples find the line by its text.

## Set one on a line

```kotlin
import com.intellij.xdebugger.XDebuggerManager
import com.intellij.xdebugger.XDebuggerUtil
import com.intellij.xdebugger.breakpoints.XBreakpointProperties
import com.intellij.xdebugger.breakpoints.XLineBreakpointType

val path = "src/demo/PoliteGreeter.java"
val anchor = "String text ="
val condition: String? = null   // for example: name.isEmpty()

val file = findProjectPsiFile(path) ?: error("no file $path")
val line = readAction {
    val offset = file.text.indexOf(anchor)
    check(offset >= 0) { "no '$anchor' in the file" }
    file.viewProvider.document!!.getLineNumber(offset)
}
val type = readAction {
    XDebuggerUtil.getInstance().lineBreakpointTypes.filter { it.canPutAt(file.virtualFile, line, project) }.maxByOrNull { it.priority }
} ?: error("no breakpoint is possible at $path:${line + 1}")
@Suppress("UNCHECKED_CAST")
type as XLineBreakpointType<XBreakpointProperties<*>>

val manager = XDebuggerManager.getInstance(project).breakpointManager
withContext(Dispatchers.EDT) {
    val breakpoint = manager.findBreakpointsAtLine(type, file.virtualFile, line).firstOrNull()
        ?: manager.addLineBreakpoint(type, file.virtualFile.url, line, type.createBreakpointProperties(file.virtualFile, line))
    if (condition != null) breakpoint.setCondition(condition)
}
println("breakpoint at $path:${line + 1}")
```

- Choose a statement inside a method. A breakpoint on the method itself is much slower: the program stops at every method to check.
- `XDebuggerUtil.toggleLineBreakpoint` removes a breakpoint that is there already. Do not use it to set one.
- With a condition, the program stops only where it is true. That beats resuming a hundred times.

## In a lambda

A line such as `names.map(n -> greet(n))` has several places to stop. The first one is not the lambda.

```kotlin
import com.intellij.xdebugger.XDebuggerManager
import com.intellij.xdebugger.XDebuggerUtil
import com.intellij.xdebugger.breakpoints.XBreakpointProperties
import com.intellij.xdebugger.breakpoints.XLineBreakpointType
import org.jetbrains.concurrency.await

val path = "src/demo/PoliteGreeter.java"
val anchor = "String text ="
val choice = 0   // print the list first, then choose

val file = findProjectPsiFile(path) ?: error("no file $path")
val line = readAction { file.viewProvider.document!!.getLineNumber(file.text.indexOf(anchor)) }
val type = readAction {
    XDebuggerUtil.getInstance().lineBreakpointTypes.filter { it.canPutAt(file.virtualFile, line, project) }.maxByOrNull { it.priority }
} ?: error("no breakpoint is possible at $path:${line + 1}")
@Suppress("UNCHECKED_CAST")
type as XLineBreakpointType<XBreakpointProperties<*>>

val position = XDebuggerUtil.getInstance().createPosition(file.virtualFile, line)!!
val variants = readAction { type.computeVariantsAsync(project, position) }.await()
readAction { variants.map { it.text } }.forEachIndexed { i, text -> println("$i: $text") }
val chosen = variants.getOrNull(choice)
if (chosen == null) {
    println("this line has one place only: set a line breakpoint")
    return
}
withContext(Dispatchers.EDT) {
    XDebuggerManager.getInstance(project).breakpointManager
        .addLineBreakpoint(type, file.virtualFile.url, line, chosen.createProperties())
}
println("breakpoint set")
```

## Stop at an exception

```kotlin
import com.intellij.debugger.ui.breakpoints.JavaExceptionBreakpointType
import com.intellij.xdebugger.XDebuggerManager
import com.intellij.xdebugger.breakpoints.XBreakpointType
import org.jetbrains.java.debugger.breakpoints.properties.JavaExceptionBreakpointProperties

val exception = "java.lang.IllegalStateException"
val type = XBreakpointType.EXTENSION_POINT_NAME.findExtensionOrFail(JavaExceptionBreakpointType::class.java)
withContext(Dispatchers.EDT) {
    XDebuggerManager.getInstance(project).breakpointManager
        .addBreakpoint(type, JavaExceptionBreakpointProperties(exception))
}
println("stops at $exception")
```

It stops where the exception is thrown, with all values still there. That is often better than any line you can guess.

## List and remove

```kotlin
import com.intellij.xdebugger.XDebuggerManager
import com.intellij.xdebugger.breakpoints.XBreakpoint
import com.intellij.xdebugger.breakpoints.XLineBreakpoint
import com.intellij.xdebugger.impl.breakpoints.XBreakpointUtil

val remove: String? = null   // a part of the line that this prints, for example "PoliteGreeter.java"

fun text(b: XBreakpoint<*>) = if (b is XLineBreakpoint<*>) "${b.presentableFilePath}:${b.line + 1}" else XBreakpointUtil.getShortText(b)

val manager = XDebuggerManager.getInstance(project).breakpointManager
val all = readAction { manager.allBreakpoints.associateWith { text(it) } }
all.forEach { (b, text) -> println("$text ${if (b.isEnabled) "" else "off"} ${b.conditionExpression?.expression.orEmpty()}") }
if (remove != null) {
    val ours = all.filterValues { remove in it }.keys
    withContext(Dispatchers.EDT) { ours.forEach { manager.removeBreakpoint(it) } }
    println("removed ${ours.size}")
}
```

The ones that are off and not in your code, such as "Any exception", belong to the IDE.
