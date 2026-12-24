package dev.redvig.intellij.api

/**
 * What a signed JAR implements to run inside the IDE. This is all that the plugin knows about the
 * code it runs, and it stays this small, so an old plugin runs the code of a new redvig.
 */
interface RedvigEntry {
    /** Runs once on a background coroutine, which is cancelled when the caller goes away. */
    suspend fun run(context: RedvigContext)
}

interface RedvigContext {
    /** The signed `arg.<name>` values of the request. */
    val arguments: Map<String, String>

    /** Sends one event to the caller. Safe to call from any thread; dropped when the caller is gone. */
    fun send(type: String, text: String)
}
