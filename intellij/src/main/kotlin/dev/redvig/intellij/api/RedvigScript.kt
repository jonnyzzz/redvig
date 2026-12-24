package dev.redvig.intellij.api

import com.intellij.openapi.project.Project

/**
 * The entry point of code that `POST /execute` runs inside the IDE.
 *
 * The CLI compiles the agent's code into a class that implements this interface and has a public
 * no-argument constructor, packs it into a JAR, and posts the JAR. The plugin loads the class in a
 * fresh class loader that sees every loaded plugin, creates one instance, and calls [run] once.
 */
interface RedvigScript {
    /** Runs on a background coroutine. Use `readAction`, `writeAction`, or `Dispatchers.EDT` as needed. */
    suspend fun run(context: RedvigContext)
}

/** What a [RedvigScript] gets from the IDE. */
interface RedvigContext {
    /** The project named by the request's `project` parameter, or null when the request named none. */
    val project: Project?

    /** Sends `value.toString()` to the caller as one `output` event. Safe to call from any thread. */
    fun println(value: Any?)
}
