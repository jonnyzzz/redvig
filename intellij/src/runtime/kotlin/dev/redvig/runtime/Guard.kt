package dev.redvig.runtime

import dev.redvig.intellij.api.RedvigContext
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.async
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlin.time.Duration.Companion.seconds

/**
 * Runs the agent's [code] so that it does not hang unseen: modal dialogs end it, and exceptions that
 * the IDE logs are reported (specs/intellij/plugin.md, § Dialogs, logged exceptions, and cancelling).
 */
internal suspend fun guarded(context: RedvigContext, code: suspend () -> Unit) = reportingExceptions(context) {
    DialogWatch(context).use { dialogs ->
        dialogs.before()
        // Not a child of this coroutine: code that is stuck in a dialog cannot be cancelled, and this must
        // still be able to end.
        val run = CoroutineScope(currentCoroutineContext().minusKey(Job)).async { code() }
        try {
            while (withTimeoutOrNull(1.seconds) { run.join() } == null) {
                // A caller that is gone shows only when an event cannot be written.
                context.send("heartbeat", "")
                dialogs.stop(run)?.let { throw Stopped(it) }
            }
            val left = dialogs.stop(run)
            run.await()
            if (left != null) throw Stopped(left)
        } finally {
            run.cancel()
            withContext(NonCancellable) { withTimeoutOrNull(5.seconds) { run.join() } }
        }
    }
}

/** Why the code did not run to its end. The caller sees only the message: a stack trace would be ours. */
internal class Stopped(message: String) : RuntimeException(message, null, false, false) {
    override fun toString() = message!!
}
