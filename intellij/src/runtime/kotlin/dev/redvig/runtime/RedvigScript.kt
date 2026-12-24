package dev.redvig.runtime

import com.intellij.openapi.project.Project
import com.intellij.openapi.project.ProjectManager
import dev.redvig.intellij.api.RedvigContext
import dev.redvig.intellij.api.RedvigEntry

/** The base of the class that redvig wraps the agent's code into; the code is the body of [script]. */
abstract class RedvigScript : RedvigEntry {
    abstract suspend fun ScriptContext.script()

    final override suspend fun run(context: RedvigContext) = guarded(context) { ScriptContext(context).script() }
}

/** What the agent's code has in scope. */
class ScriptContext(private val context: RedvigContext) {
    /** The project that redvig chose for this run. */
    val project: Project by lazy {
        val id = context.arguments["project"] ?: error("No project is open in this IDE")
        ProjectManager.getInstance().openProjects.firstOrNull { it.locationHash == id && !it.isDisposed }
            ?: error("The project was closed")
    }

    /** Prints the values, separated by spaces, and ends the line. Safe to call from any thread. */
    fun println(vararg values: Any?) = context.send("output", values.joinToString(" "))
}
