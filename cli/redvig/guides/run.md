<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Run configurations

List, create, and start run configurations, and read the output of the program.

## List them

```kotlin
import com.intellij.execution.RunManager

val manager = RunManager.getInstance(project)
manager.allSettings.forEach { println("${it.type.displayName}: ${it.name}${if (it.isTemporary) " (temporary)" else ""}") }
println("selected: ${manager.selectedConfiguration?.name}")
```

## Create one for a main class

```kotlin
import com.intellij.execution.RunManager
import com.intellij.execution.application.ApplicationConfiguration
import com.intellij.execution.application.ApplicationConfigurationType
import com.intellij.openapi.module.ModuleUtilCore
import com.intellij.psi.JavaPsiFacade

val mainClass = "demo.Main"
val name = "Main"

val module = smartReadAction {
    val type = JavaPsiFacade.getInstance(project).findClass(mainClass, projectScope()) ?: error("no class $mainClass")
    ModuleUtilCore.findModuleForPsiElement(type) ?: error("$mainClass is in no module")
}
val manager = RunManager.getInstance(project)
val settings = manager.createConfiguration(name, ApplicationConfigurationType::class.java)
(settings.configuration as ApplicationConfiguration).apply {
    mainClassName = mainClass
    setModule(module)
    programParameters = "World"
}
settings.isTemporary = true   // the IDE deletes old temporary ones by itself
manager.addConfiguration(settings)
readAction { settings.configuration.checkConfiguration() }   // throws when something is missing
println("created $name in module ${module.name}")
```

## Start one, and wait for its output

It builds the project first, as the Run button does.

```kotlin
import com.intellij.execution.ExecutionListener
import com.intellij.execution.ExecutionManager
import com.intellij.execution.ProgramRunnerUtil
import com.intellij.execution.RunManager
import com.intellij.execution.executors.DefaultRunExecutor
import com.intellij.execution.process.ProcessEvent
import com.intellij.execution.process.ProcessHandler
import com.intellij.execution.process.ProcessListener
import com.intellij.execution.runners.ExecutionEnvironment
import com.intellij.openapi.util.Key

val name = "Main"
val seconds = 60L

val settings = RunManager.getInstance(project).findConfigurationByName(name) ?: error("no configuration $name")
val output = StringBuffer()
val exit = CompletableDeferred<Int>()
project.messageBus.connect(disposable).subscribe(ExecutionManager.EXECUTION_TOPIC, object : ExecutionListener {
    fun ours(env: ExecutionEnvironment) = env.runnerAndConfigurationSettings?.name == name

    override fun processStarting(executorId: String, env: ExecutionEnvironment, handler: ProcessHandler) {
        if (ours(env)) handler.addProcessListener(object : ProcessListener {
            override fun onTextAvailable(event: ProcessEvent, outputType: Key<*>) { output.append(event.text) }
            override fun processTerminated(event: ProcessEvent) { exit.complete(event.exitCode) }
        })
    }

    override fun processNotStarted(executorId: String, env: ExecutionEnvironment) {
        if (ours(env)) exit.completeExceptionally(IllegalStateException("$name did not start; does the project compile?"))
    }
})
withContext(Dispatchers.EDT) {
    ProgramRunnerUtil.executeConfiguration(settings, DefaultRunExecutor.getRunExecutorInstance())
}
val code = withTimeoutOrNull(seconds * 1000) { exit.await() }
println(output.toString().lines().takeLast(100).joinToString("\n"))
println(if (code == null) "still running after $seconds s" else "exit code $code")
```

A server does not end. Read its output for a few seconds, and stop it when you are done:

```kotlin
import com.intellij.execution.ui.RunContentManager

val name = "Main"
val running = RunContentManager.getInstance(project).allDescriptors.filter { it.displayName == name }
running.mapNotNull { it.processHandler }.filter { !it.isProcessTerminated }.forEach { it.destroyProcess() }
println("stopped ${running.size}")
```
