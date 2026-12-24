<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Maven projects

Import a Maven project after a change of `pom.xml`, read its model, and run goals in the IDE.

For a build or a test, `./mvnw` in your shell works as always. The IDE needs an import when dependencies or modules change: before
that, new classes do not resolve in it.

## Import

```kotlin
import org.jetbrains.idea.maven.buildtool.MavenSyncSpec
import org.jetbrains.idea.maven.project.MavenProjectsManager

val maven = MavenProjectsManager.getInstance(project)
if (!maven.isMavenizedProject) {
    error("the IDE does not know this as a Maven project; ask the user to open pom.xml in it, and to choose Add as Maven Project")
}
maven.scheduleUpdateAllMavenProjects(MavenSyncSpec.full("redvig", true))
awaitConfiguration()

println("${maven.projects.size} Maven projects")
for (module in maven.projects) {
    println("${module.mavenId}  ${module.path}")
    module.problems.forEach { println("  problem: ${it.description}") }
}
```

It can download a lot. Set `--timeout 1800` for the first import of a large project.

## Dependencies as resolved

```kotlin
import org.jetbrains.idea.maven.project.MavenProjectsManager

for (module in MavenProjectsManager.getInstance(project).projects) {
    println(module.mavenId)
    module.dependencies.sortedBy { it.displayStringSimple }.forEach { println("  ${it.displayStringSimple} ${it.scope}") }
}
```

## Run a goal in the IDE

```kotlin
import com.intellij.execution.ExecutionListener
import com.intellij.execution.ExecutionManager
import com.intellij.execution.process.ProcessEvent
import com.intellij.execution.process.ProcessHandler
import com.intellij.execution.process.ProcessListener
import com.intellij.execution.runners.ExecutionEnvironment
import com.intellij.openapi.util.Key
import org.jetbrains.idea.maven.execution.MavenRunConfiguration
import org.jetbrains.idea.maven.execution.MavenRunConfigurationType
import org.jetbrains.idea.maven.execution.MavenRunnerParameters

val goals = listOf("test", "-Dtest=GreeterTest#greets")
val seconds = 600L

val output = StringBuffer()
val exit = CompletableDeferred<Int>()
project.messageBus.connect(disposable).subscribe(ExecutionManager.EXECUTION_TOPIC, object : ExecutionListener {
    override fun processStarting(executorId: String, env: ExecutionEnvironment, handler: ProcessHandler) {
        if (env.runProfile is MavenRunConfiguration) handler.addProcessListener(object : ProcessListener {
            override fun onTextAvailable(event: ProcessEvent, outputType: Key<*>) { output.append(event.text) }
            override fun processTerminated(event: ProcessEvent) { exit.complete(event.exitCode) }
        })
    }
})
withContext(Dispatchers.EDT) {
    val parameters = MavenRunnerParameters(true, project.basePath!!, null as String?, goals, emptyList())
    MavenRunConfigurationType.runConfiguration(project, parameters, null)
}
val code = withTimeoutOrNull(seconds * 1000) { exit.await() }
val noise = listOf("[IJ]", "Progress (", "Download")
println(output.toString().lines().filter { line -> line.isNotBlank() && noise.none { line.startsWith(it) } }.takeLast(60).joinToString("\n"))
println(if (code == null) "still running after $seconds s" else "exit code $code")
```

In a project with many modules, add `-pl MODULE -am`.

## A class is missing

1. Is the dependency in the list above? If not, look at the problems of the import.
2. Is it generated code? Run `./mvnw generate-sources` in your shell, then import again.
3. Does nothing resolve, not even `String`? The project has no JDK: `ide guide project-model`.
