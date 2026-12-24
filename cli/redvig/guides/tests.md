<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Run tests

Run a test class or method in the IDE, and get each result with its message and stack trace.

In a Maven or Gradle project, the build tool's own command in your shell is the reference, and is often the simplest way. Run tests in
the IDE when you want results as data, only a few tests, or the debugger (`ide guide debug`).

## Run a JUnit class or method

This builds, runs, waits, and prints. For another framework, see below.

```kotlin
import com.intellij.execution.ExecutionListener
import com.intellij.execution.ExecutionManager
import com.intellij.execution.ProgramRunnerUtil
import com.intellij.execution.RunManager
import com.intellij.execution.executors.DefaultRunExecutor
import com.intellij.execution.junit.JUnitConfiguration
import com.intellij.execution.junit.JUnitConfigurationType
import com.intellij.execution.runners.ExecutionEnvironment
import com.intellij.execution.testframework.sm.runner.SMTRunnerEventsAdapter
import com.intellij.execution.testframework.sm.runner.SMTRunnerEventsListener
import com.intellij.execution.testframework.sm.runner.SMTestProxy
import com.intellij.openapi.module.ModuleUtilCore
import com.intellij.psi.JavaPsiFacade

val testClass = "demo.GreeterTest"
val testMethod: String? = null   // null: the whole class
val seconds = 300L

val module = smartReadAction {
    val type = JavaPsiFacade.getInstance(project).findClass(testClass, projectScope()) ?: error("no class $testClass")
    ModuleUtilCore.findModuleForPsiElement(type) ?: error("$testClass is in no module")
}
val manager = RunManager.getInstance(project)
val name = "Agent: " + listOfNotNull(testClass, testMethod).joinToString(".")
val settings = manager.createConfiguration(name, JUnitConfigurationType::class.java)
(settings.configuration as JUnitConfiguration).apply {
    persistentData.MAIN_CLASS_NAME = testClass
    persistentData.METHOD_NAME = testMethod.orEmpty()
    persistentData.TEST_OBJECT = if (testMethod == null) JUnitConfiguration.TEST_CLASS else JUnitConfiguration.TEST_METHOD
    setModule(module)
}
settings.isTemporary = true
manager.addConfiguration(settings)
readAction { settings.configuration.checkConfiguration() }

val finished = CompletableDeferred<SMTestProxy.SMRootTestProxy>()
val bus = project.messageBus.connect(disposable)
bus.subscribe(SMTRunnerEventsListener.TEST_STATUS, object : SMTRunnerEventsAdapter() {
    override fun onTestingFinished(root: SMTestProxy.SMRootTestProxy) { finished.complete(root) }
})
bus.subscribe(ExecutionManager.EXECUTION_TOPIC, object : ExecutionListener {
    override fun processNotStarted(executorId: String, env: ExecutionEnvironment) {
        finished.completeExceptionally(IllegalStateException("the tests did not start; does the project compile?"))
    }
})
withContext(Dispatchers.EDT) {
    ProgramRunnerUtil.executeConfiguration(settings, DefaultRunExecutor.getRunExecutorInstance())
}
val root = withTimeoutOrNull(seconds * 1000) { finished.await() } ?: error("no result after $seconds s")
val tests = root.allTests.filterIsInstance<SMTestProxy>().filter { it.isLeaf && it !== root }
val failed = tests.filter { it.isDefect }
println(if (tests.isEmpty()) "NO TESTS RAN" else if (failed.isEmpty()) "PASSED" else "FAILED")
println("${tests.size} tests, ${failed.size} failed, ${tests.count { it.isIgnored }} ignored")
for (test in failed.take(10)) {
    println("${test.locationUrl ?: test.name}: ${test.errorMessage}")
    test.diffViewerProvider?.let { println("  expected: ${it.left}\n  actual:   ${it.right}") }
    test.stacktrace?.lines()?.take(10)?.forEach { println("  $it") }
}
```

- "NO TESTS RAN" is a failure of the check. The class has no tests, or it is excluded.
- Two test runs at the same time would mix here: this takes the first run that ends.
- `JUnitConfiguration` needs no build tool, so it lacks what the build adds, such as JVM arguments. If a test fails only here, run it with
  the build tool.

## Any other test configuration

pytest, Jest, Go, and others report to the same `TEST_STATUS`. Create or pick the configuration, then use the code above from
`val finished` on:

```kotlin
import com.intellij.execution.RunManager

val settings = RunManager.getInstance(project).allSettings.firstOrNull { it.name == "All tests" }
println(settings?.let { "${it.type.displayName}: ${it.name}" } ?: "no such configuration; see `ide guide run`")
```

The IDE can also make a configuration for a place in the code, as the green arrow in the editor does:

```kotlin
import com.intellij.execution.RunManager
import com.intellij.execution.actions.ConfigurationContext

val file = findProjectPsiFile("test/demo/GreeterTest.java") ?: error("no such file")
val anchor = "GreeterTest"
val settings = smartReadAction {
    val element = file.findElementAt(file.text.indexOf(anchor)) ?: error("no '$anchor' in the file")
    ConfigurationContext(element).createConfigurationsFromContext()?.firstOrNull()?.configurationSettings
} ?: error("nothing to run at this place")
settings.isTemporary = true
RunManager.getInstance(project).addConfiguration(settings)
println("${settings.type.displayName}: ${settings.name}")
```

In a Gradle project this gives a Gradle configuration, which runs the tests the way the build does.
