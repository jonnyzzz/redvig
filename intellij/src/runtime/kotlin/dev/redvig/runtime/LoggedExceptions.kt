/*
 * Adapted from ExceptionCaptureService of mcp-steroid 0.102 (devrig).
 * Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0.
 */
package dev.redvig.runtime

import com.intellij.ide.plugins.PluginUtil
import com.intellij.openapi.util.text.StringUtil
import dev.redvig.intellij.api.RedvigContext
import java.util.concurrent.atomic.AtomicInteger
import java.util.logging.Handler
import java.util.logging.Level
import java.util.logging.LogRecord
import java.util.logging.Logger
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch

/** After these, only a count: one defect can log hundreds, and all are in idea.log. */
private const val MAX = 3

/** Sends each exception that any part of the IDE logs as an error while [body] runs, as an `exception` event. */
internal suspend fun reportingExceptions(context: RedvigContext, body: suspend () -> Unit) = coroutineScope {
    // The logging thread may be the event thread, which must not wait for the caller to read.
    val found = Channel<String>(MAX)
    val count = AtomicInteger()
    val handler = object : Handler() {
        override fun publish(record: LogRecord) {
            if (record.level.intValue() < Level.SEVERE.intValue()) return
            val thrown = record.thrown ?: return
            if (count.incrementAndGet() <= MAX) found.trySend(describe(record.message, thrown))
        }
        override fun flush() = Unit
        override fun close() = Unit
    }
    val root = Logger.getLogger("")
    val sender = launch { for (text in found) context.send("exception", text) }
    root.addHandler(handler)
    try {
        body()
    } finally {
        root.removeHandler(handler)
        found.close()
        val more = count.get() - MAX
        // The caller must see these before the last event. A cancelled caller is gone anyway.
        sender.join()
        if (more > 0) context.send("exception", "the IDE logged $more more exceptions; see idea.log")
    }
}

private fun describe(message: String?, thrown: Throwable): String {
    val plugin = runCatching { PluginUtil.getInstance().findPluginId(thrown)?.idString }.getOrNull()
    val from = if (plugin == null) "" else " of the plugin $plugin"
    val trace = thrown.stackTraceToString().lineSequence().take(20).joinToString("\n")
    return StringUtil.first("the IDE logged an exception$from: ${message.orEmpty()}\n$trace", 3000, true)
}
