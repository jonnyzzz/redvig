package dev.redvig.runtime

import com.intellij.openapi.application.EDT
import com.intellij.openapi.application.ModalityState
import com.intellij.openapi.application.asContextElement
import dev.redvig.intellij.api.RedvigContext
import dev.redvig.intellij.api.RedvigEntry
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

/** What the caller did wrong or has to do next: a message without a stack trace. */
internal class Failure(message: String) : Exception(message)

/** An action of `redvig ide`. It prints with `output` events, and `failed` says why it could not do its work. */
abstract class Action : RedvigEntry {
    internal abstract suspend fun act(context: RedvigContext)

    final override suspend fun run(context: RedvigContext) {
        try {
            act(context)
        } catch (e: Failure) {
            context.send("failed", e.message!!)
        }
    }
}

/** The event thread, also while a modal dialog is open. */
internal val eventThread = Dispatchers.EDT + ModalityState.any().asContextElement()

/** Runs [block] on the event thread, unless that stays busy. */
internal suspend fun <T> onEventThread(block: () -> T): T {
    val result = withTimeoutOrNull(60.seconds) { withContext(eventThread) { listOf(block()) } }
    return (result ?: throw Failure("the IDE does not respond: its event thread is busy")).single()
}
