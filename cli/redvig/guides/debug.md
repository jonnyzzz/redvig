<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Debug a program or a test

Find a bug by running to a breakpoint and looking at the values. Read this one first.

The debugger answers what the code really does: which branch, which value, who called. Use it when reading the code left you with a
guess.

1. **Set a breakpoint** on a statement that runs before the bug shows: `ide guide breakpoints`.
2. **Start in debug mode, and wait** for the stop: below.
3. **Look**: variables, expressions, the call stack: `ide guide debug-values`.
4. **Step or resume**, and look again.
5. **Clean up**: below. Do it also when something failed.

Make each of these a run of its own. The session lives in the IDE, and the next run finds it as `currentSession`.

## Start, and wait for the stop

It needs a run configuration: `ide guide run` creates one for a main class, `ide guide tests` one for a test.

```kotlin
import com.intellij.execution.ProgramRunnerUtil
import com.intellij.execution.RunManager
import com.intellij.execution.executors.DefaultDebugExecutor
import com.intellij.xdebugger.XDebugProcess
import com.intellij.xdebugger.XDebugSession
import com.intellij.xdebugger.XDebugSessionListener
import com.intellij.xdebugger.XDebuggerManager
import com.intellij.xdebugger.XDebuggerManagerListener

val name = "Main"
val seconds = 120L

val settings = RunManager.getInstance(project).findConfigurationByName(name) ?: error("no configuration $name")
val stop = CompletableDeferred<String>()
project.messageBus.connect(disposable).subscribe(XDebuggerManager.TOPIC, object : XDebuggerManagerListener {
    override fun processStarted(debugProcess: XDebugProcess) {
        val session: XDebugSession = debugProcess.session
        session.addSessionListener(object : XDebugSessionListener {
            override fun sessionPaused() {
                val place = session.currentPosition
                stop.complete("stopped at ${place?.file?.path}:${place?.line?.plus(1)}")
            }
            override fun sessionStopped() { stop.complete("the program ended without a stop") }
        }, disposable)
    }
})
withContext(Dispatchers.EDT) {
    ProgramRunnerUtil.executeConfiguration(settings, DefaultDebugExecutor.getDebugExecutorInstance())
}
println(withTimeoutOrNull(seconds * 1000) { stop.await() } ?: "no stop after $seconds s")
```

- **It ended without a stop:** the line never ran, or the breakpoint is not valid. A valid one is on a line with code, and in a class that the
  program loads.
- **No stop at all:** does the project compile? The program may also wait for input, or run something long.

## Clean up

```kotlin
import com.intellij.execution.RunManager
import com.intellij.xdebugger.XDebuggerManager

val names = setOf("Main")   // only what you created
withContext(Dispatchers.EDT) {
    val sessions = XDebuggerManager.getInstance(project).debugSessions.filter { it.sessionName in names }
    sessions.forEach { it.stop() }
    val manager = RunManager.getInstance(project)
    val temporary = manager.allSettings.filter { it.name in names && it.isTemporary }
    temporary.forEach { manager.removeConfiguration(it) }
    println("stopped ${sessions.size} sessions, removed ${temporary.size} configurations")
}
```

Remove your breakpoints too, and leave those of the user.
