<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Results of the last test run

Read the test tree of a run that the user or an earlier run started.

```kotlin
import com.intellij.build.BuildView
import com.intellij.execution.testframework.sm.runner.SMTestProxy
import com.intellij.execution.testframework.sm.runner.ui.SMTRunnerConsoleView
import com.intellij.execution.ui.ExecutionConsole
import com.intellij.execution.ui.RunContentManager

// Gradle and Maven put the test console inside a build view.
fun testConsole(console: ExecutionConsole?): SMTRunnerConsoleView? = when (console) {
    is SMTRunnerConsoleView -> console
    is BuildView -> testConsole(console.consoleView)
    else -> null
}

val runs = RunContentManager.getInstance(project).allDescriptors
val run = runs.lastOrNull { testConsole(it.executionConsole) != null }
if (run == null) {
    println("no test run is open. Runs: " + runs.map { it.displayName })
    return
}
val root = testConsole(run.executionConsole)!!.resultsViewer.testsRootNode as SMTestProxy.SMRootTestProxy
val tests = root.allTests.filterIsInstance<SMTestProxy>().filter { it.isLeaf && it !== root }
val state = if (root.isInProgress) "still running" else if (tests.any { it.isDefect }) "failed" else "ended"
println("${run.displayName}: $state, ${tests.size} tests, ${tests.count { it.isDefect }} failed, ${tests.count { it.isIgnored }} ignored")

fun print(test: SMTestProxy, depth: Int) {
    val mark = if (test.isDefect) "FAIL" else if (test.isIgnored) "skip" else if (test.isInProgress) "...." else "ok  "
    println("$mark ${"  ".repeat(depth)}${test.name} ${test.duration ?: 0} ms")
    test.children.forEach { print(it, depth + 1) }
}
root.children.take(100).forEach { print(it, 0) }
tests.filter { it.isDefect }.take(10).forEach { println("\n${it.locationUrl}\n${it.errorMessage}\n${it.stacktrace?.take(2000)}") }
```

- A closed tab in the Run window is gone. Maven also leaves reports in `target/surefire-reports`, and Gradle in
  `build/test-results`. Read them with `redvig rg '<failure' --no-ignore PATH`.
- The slowest tests: `tests.sortedByDescending { it.duration ?: 0 }.take(10)`.
- To run a test yourself and wait for it: `ide guide tests`.
