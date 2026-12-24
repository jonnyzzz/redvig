<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Attach the debugger to a running JVM

Debug a program that runs elsewhere: in a container, on a server, or started by a script.

Start the target with a debug port. `suspend=y` in place of `n` waits for you, for a bug at the start.

```sh
java -agentlib:jdwp=transport=dt_socket,server=y,suspend=n,address=*:5005 -jar app.jar
docker run -p 5005:5005 -e JAVA_TOOL_OPTIONS='-agentlib:jdwp=transport=dt_socket,server=y,suspend=n,address=*:5005' IMAGE
./gradlew test --debug-jvm   # and ./mvnw test -Dmaven.surefire.debug: both wait on port 5005
```

Then attach, with the breakpoints already set (`ide guide breakpoints`):

```kotlin
import com.intellij.execution.ProgramRunnerUtil
import com.intellij.execution.RunManager
import com.intellij.execution.executors.DefaultDebugExecutor
import com.intellij.execution.remote.RemoteConfiguration
import com.intellij.execution.remote.RemoteConfigurationType
import com.intellij.xdebugger.XDebugProcess
import com.intellij.xdebugger.XDebuggerManager
import com.intellij.xdebugger.XDebuggerManagerListener

val host = "localhost"
val port = "5005"

val name = "Attach $host:$port"
val manager = RunManager.getInstance(project)
val settings = manager.createConfiguration(name, RemoteConfigurationType::class.java)
(settings.configuration as RemoteConfiguration).apply {
    HOST = host
    PORT = port
    USE_SOCKET_TRANSPORT = true
    SERVER_MODE = false
}
settings.isTemporary = true
manager.addConfiguration(settings)

val started = CompletableDeferred<String>()
project.messageBus.connect(disposable).subscribe(XDebuggerManager.TOPIC, object : XDebuggerManagerListener {
    override fun processStarted(debugProcess: XDebugProcess) { started.complete(debugProcess.session.sessionName) }
})
withContext(Dispatchers.EDT) {
    ProgramRunnerUtil.executeConfiguration(settings, DefaultDebugExecutor.getDebugExecutorInstance())
}
println(withTimeoutOrNull(30_000) { started.await() }?.let { "attached: $it" } ?: "not attached; does $host:$port listen?")
```

Trigger the code in the target, for example with `curl`, and wait for the stop:

```kotlin
import com.intellij.xdebugger.XDebuggerManager

val session = XDebuggerManager.getInstance(project).currentSession ?: error("no debug session")
withTimeoutOrNull(60_000) { while (!session.isSuspended && !session.isStopped) delay(100) }
val place = session.currentPosition
println(if (session.isSuspended) "stopped at ${place?.file?.path}:${place?.line?.plus(1)}" else "no stop")
```

- The code of the target must be the code of the project. Another version stops at wrong lines, or not at all.
- When you are done, end the session as in `ide guide debug`. The target runs on. A stopped target holds up all its users, so never
  leave it stopped.
- An open debug port lets anybody who reaches it run code. Keep it on localhost.
