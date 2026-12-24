<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Gradle projects

Import a Gradle project after a change of its build files, and run tasks and tests in the IDE.

For a build or a test, `./gradlew` in your shell works as always. The IDE needs an import when dependencies or modules change: before
that, new classes do not resolve in it.

## Import

```kotlin
import com.intellij.openapi.externalSystem.importing.ImportSpecBuilder
import com.intellij.openapi.externalSystem.service.project.manage.ProjectDataImportListener
import com.intellij.openapi.externalSystem.util.ExternalSystemUtil
import com.intellij.openapi.module.ModuleManager
import org.jetbrains.plugins.gradle.settings.GradleSettings
import org.jetbrains.plugins.gradle.util.GradleConstants

val path = project.basePath!!
if (GradleSettings.getInstance(project).getLinkedProjectSettings(path) == null) {
    error("the IDE does not know $path as a Gradle project; ask the user to open it in the IDE, and to import it")
}
val done = CompletableDeferred<String>()
project.messageBus.connect(disposable).subscribe(ProjectDataImportListener.TOPIC, object : ProjectDataImportListener {
    override fun onFinalTasksFinished(projectPath: String?) { done.complete("imported") }
    override fun onImportFailed(projectPath: String?, t: Throwable) { done.complete("FAILED: ${t.message}") }
})
ExternalSystemUtil.refreshProject(path, ImportSpecBuilder(project, GradleConstants.SYSTEM_ID).withCallback { ok ->
    if (!ok) done.complete("FAILED: see the Build window, or run ./gradlew help")
})
println(done.await())
awaitConfiguration()
println(readAction { ModuleManager.getInstance(project).modules.map { it.name } })
```

It can download a lot. Set `--timeout 1800` for the first import of a large project.

## Run a task, or tests

```kotlin
import com.intellij.openapi.externalSystem.model.execution.ExternalSystemTaskExecutionSettings
import com.intellij.openapi.externalSystem.model.task.ExternalSystemTaskId
import com.intellij.openapi.externalSystem.model.task.ExternalSystemTaskNotificationListener
import com.intellij.openapi.externalSystem.service.notification.ExternalSystemProgressNotificationManager
import com.intellij.openapi.externalSystem.task.TaskCallback
import com.intellij.openapi.externalSystem.util.ExternalSystemUtil
import com.intellij.execution.executors.DefaultRunExecutor
import com.intellij.openapi.externalSystem.service.execution.ProgressExecutionMode
import org.jetbrains.plugins.gradle.util.GradleConstants

val tasks = listOf(":test", "--tests", "demo.GreeterTest")

val output = StringBuffer()
ExternalSystemProgressNotificationManager.getInstance().addNotificationListener(object : ExternalSystemTaskNotificationListener {
    override fun onTaskOutput(id: ExternalSystemTaskId, text: String, stdOut: Boolean) {
        if (id.projectSystemId == GradleConstants.SYSTEM_ID) output.append(text)
    }
}, disposable)
val settings = ExternalSystemTaskExecutionSettings().apply {
    externalProjectPath = project.basePath
    taskNames = tasks
    externalSystemIdString = GradleConstants.SYSTEM_ID.id
}
val done = CompletableDeferred<Boolean>()
withContext(Dispatchers.EDT) {
    ExternalSystemUtil.runTask(settings, DefaultRunExecutor.EXECUTOR_ID, project, GradleConstants.SYSTEM_ID, object : TaskCallback {
        override fun onSuccess() { done.complete(true) }
        override fun onFailure() { done.complete(false) }
    }, ProgressExecutionMode.IN_BACKGROUND_ASYNC, false)
}
val ok = done.await()
println(output.toString().lines().takeLast(60).joinToString("\n"))
println(if (ok) "OK" else "FAILED")
```

- Gradle skips a test task that is up to date. Add `--rerun` to run it again.
- "No tests found for given includes" is a failure of the filter, not of the code.
- For results per test, read `build/test-results`, or `ide guide test-results`.

## A class is missing

1. Did the import work? A failed import leaves the old model.
2. Is it generated code? Run the task that generates it, then import again.
3. Does nothing resolve, not even `String`? The project has no JDK: `ide guide project-model`.
