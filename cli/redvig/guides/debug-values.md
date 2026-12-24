<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Values, call stack, and steps

Look into a stopped program: variables, expressions, frames, and threads. Then step on.

These need a stopped session (`ide guide debug`). When the program runs on, all values become invalid: ask again after each step.

## Where it stopped, and the variables

```kotlin
import com.intellij.xdebugger.XDebuggerManager
import com.intellij.xdebugger.frame.XCompositeNode
import com.intellij.xdebugger.frame.XDebuggerTreeNodeHyperlink
import com.intellij.xdebugger.frame.XFullValueEvaluator
import com.intellij.xdebugger.frame.XNamedValue
import com.intellij.xdebugger.frame.XStackFrame
import com.intellij.xdebugger.frame.XValue
import com.intellij.xdebugger.frame.XValueChildrenList
import com.intellij.xdebugger.frame.XValueContainer
import com.intellij.xdebugger.frame.XValueNode
import com.intellij.xdebugger.frame.XValuePlace
import com.intellij.xdebugger.frame.presentation.XValuePresentation
import com.intellij.xdebugger.impl.ui.tree.nodes.XValuePresentationUtil
import com.intellij.ui.SimpleTextAttributes
import javax.swing.Icon

/** The text that the debugger shows for a value. */
suspend fun text(value: XValue): String {
    val result = CompletableDeferred<String>()
    value.computePresentation(object : XValueNode {
        fun set(type: String?, text: String) {
            // The first answer can be a placeholder.
            if ("Collecting data" !in text) result.complete(listOfNotNull(type, text).joinToString(" "))
        }
        override fun setPresentation(icon: Icon?, type: String?, value: String, hasChildren: Boolean) = set(type, value)
        override fun setPresentation(icon: Icon?, presentation: XValuePresentation, hasChildren: Boolean) =
            set(presentation.type, XValuePresentationUtil.computeValueText(presentation))
        override fun setFullValueEvaluator(fullValueEvaluator: XFullValueEvaluator) {}
        override fun isObsolete() = false
    }, XValuePlace.TREE)
    return withTimeoutOrNull(10_000) { result.await() } ?: "no answer"
}

/** The variables of a frame, or the fields of a value. */
suspend fun children(of: XValueContainer): List<Pair<String, XValue>> {
    val all = java.util.concurrent.CopyOnWriteArrayList<Pair<String, XValue>>()
    val done = CompletableDeferred<Unit>()
    of.computeChildren(object : XCompositeNode {
        override fun addChildren(children: XValueChildrenList, last: Boolean) {
            for (i in 0 until children.size()) all += children.getName(i) to children.getValue(i)
            (children.topGroups + children.bottomGroups).forEach { group -> all += "(${group.name})" to object : XNamedValue(group.name) {
                override fun computePresentation(node: XValueNode, place: XValuePlace) = node.setPresentation(null, null, "group", true)
            } }
            if (last) done.complete(Unit)
        }
        override fun tooManyChildren(remaining: Int) { done.complete(Unit) }
        override fun setAlreadySorted(alreadySorted: Boolean) {}
        override fun setErrorMessage(errorMessage: String) { done.complete(Unit) }
        override fun setErrorMessage(errorMessage: String, link: XDebuggerTreeNodeHyperlink?) { done.complete(Unit) }
        override fun setMessage(message: String, icon: Icon?, attributes: SimpleTextAttributes, link: XDebuggerTreeNodeHyperlink?) {}
        override fun isObsolete() = false
    })
    withTimeoutOrNull(10_000) { done.await() }
    return all
}

val session = XDebuggerManager.getInstance(project).currentSession ?: error("no debug session")
check(session.isSuspended) { "the program is running" }
val frame: XStackFrame = session.currentStackFrame ?: error("no frame")
println("${frame.sourcePosition?.file?.name}:${frame.sourcePosition?.line?.plus(1)}")
for ((name, value) in children(frame)) {
    println("$name = ${text(value)}")
    if (name == "this") children(value).take(30).forEach { (field, v) -> println("  $field = ${text(v)}") }
}
```

## Evaluate an expression

It runs in the program, in the language of the frame. It can call methods, and change the state too.

```kotlin
import com.intellij.xdebugger.XDebuggerManager
import com.intellij.xdebugger.evaluation.XDebuggerEvaluator
import com.intellij.xdebugger.frame.XFullValueEvaluator
import com.intellij.xdebugger.frame.XValue
import com.intellij.xdebugger.frame.XValueNode
import com.intellij.xdebugger.frame.XValuePlace
import com.intellij.xdebugger.frame.presentation.XValuePresentation
import com.intellij.xdebugger.impl.ui.tree.nodes.XValuePresentationUtil
import javax.swing.Icon

val expressions = listOf("name", "prefix.length()")

val session = XDebuggerManager.getInstance(project).currentSession ?: error("no debug session")
val frame = session.currentStackFrame ?: error("the program is not stopped")
val evaluator = frame.evaluator ?: error("no expressions in this frame")

suspend fun evaluate(expression: String): String {
    val value = CompletableDeferred<XValue>()
    evaluator.evaluate(expression, object : XDebuggerEvaluator.XEvaluationCallback {
        override fun evaluated(result: XValue) { value.complete(result) }
        override fun errorOccurred(errorMessage: String) { value.completeExceptionally(IllegalArgumentException(errorMessage)) }
    }, frame.sourcePosition)
    val shown = CompletableDeferred<String>()
    try {
        withTimeout(30_000) { value.await() }.computePresentation(object : XValueNode {
            fun set(text: String) { if ("Collecting data" !in text) shown.complete(text) }
            override fun setPresentation(icon: Icon?, type: String?, value: String, hasChildren: Boolean) = set(value)
            override fun setPresentation(icon: Icon?, presentation: XValuePresentation, hasChildren: Boolean) =
                set(XValuePresentationUtil.computeValueText(presentation))
            override fun setFullValueEvaluator(fullValueEvaluator: XFullValueEvaluator) {}
            override fun isObsolete() = false
        }, XValuePlace.TREE)
    } catch (e: IllegalArgumentException) {
        return "error: ${e.message}"
    }
    return withTimeoutOrNull(10_000) { shown.await() } ?: "no answer"
}
expressions.forEach { println("$it = ${evaluate(it)}") }
```

For a long object, evaluate what you need: `users.size()`, or `users.stream().filter(u -> u.id == 7).toList().toString()`.

## Step, or resume

```kotlin
import com.intellij.xdebugger.XDebugSessionListener
import com.intellij.xdebugger.XDebuggerManager

val session = XDebuggerManager.getInstance(project).currentSession ?: error("no debug session")
check(session.isSuspended) { "the program is running" }
val stop = CompletableDeferred<String>()
session.addSessionListener(object : XDebugSessionListener {
    override fun sessionPaused() {
        stop.complete("stopped at ${session.currentPosition?.file?.name}:${session.currentPosition?.line?.plus(1)}")
    }
    override fun sessionStopped() { stop.complete("the program ended") }
}, disposable)
withContext(Dispatchers.EDT) {
    session.stepOver(false)   // or stepInto(), stepOut(), resume()
}
println(withTimeoutOrNull(60_000) { stop.await() } ?: "still running; session.pause() stops it")
```

A step over the last line of a method lands in the caller, where other variables are in scope.

## Threads and their call stacks

```kotlin
import com.intellij.xdebugger.XDebuggerManager
import com.intellij.xdebugger.frame.XExecutionStack
import com.intellij.xdebugger.frame.XStackFrame

val session = XDebuggerManager.getInstance(project).currentSession ?: error("no debug session")
val context = session.suspendContext ?: error("the program is running")

suspend fun frames(stack: XExecutionStack): List<XStackFrame> {
    val all = java.util.concurrent.CopyOnWriteArrayList<XStackFrame>()
    val done = CompletableDeferred<Unit>()
    stack.computeStackFrames(0, object : XExecutionStack.XStackFrameContainer {
        override fun addStackFrames(stackFrames: List<XStackFrame>, last: Boolean) {
            all += stackFrames
            if (last) done.complete(Unit)
        }
        override fun errorOccurred(errorMessage: String) { done.complete(Unit) }
        override fun isObsolete() = false
    })
    withTimeoutOrNull(10_000) { done.await() }
    return all
}

val active = context.activeExecutionStack
for (stack in (listOfNotNull(active) + context.executionStacks).distinct().take(20)) {
    println(stack.displayName)
    frames(stack).take(15).forEach { println("  ${it.sourcePosition?.file?.name}:${it.sourcePosition?.line?.plus(1)}") }
}
```

A frame without a source shows as `null`. For a deadlock of a program that is not in the debugger, `jstack PID` in your shell is
faster.
