/*
 * Adapted from DialogWindowsLookup, DialogKiller, and McpScriptContextImpl of mcp-steroid 0.102 (devrig).
 * Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0.
 */
package dev.redvig.runtime

import com.intellij.ide.IdeEventQueue
import com.intellij.openapi.application.ApplicationManager
import com.intellij.openapi.application.ModalityState
import com.intellij.openapi.diagnostic.logger
import com.intellij.openapi.ui.DialogWrapper
import com.intellij.openapi.ui.DialogWrapperDialog
import com.intellij.openapi.ui.ExitActionType
import com.intellij.openapi.util.Disposer
import com.intellij.openapi.util.text.StringUtil
import dev.redvig.intellij.api.RedvigContext
import java.awt.Component
import java.awt.Container
import java.awt.Dialog
import java.awt.Window
import java.awt.event.KeyEvent
import java.awt.event.MouseEvent
import javax.swing.AbstractButton
import javax.swing.JButton
import javax.swing.JLabel
import javax.swing.text.JTextComponent
import kotlin.coroutines.resume
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeSource
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withTimeoutOrNull

private const val HOW = "`ide run --dialogs close` closes the dialogs that are open and then runs the code; " +
    "`--dialogs allow` runs it and leaves dialogs alone"

/**
 * Finds the modal dialogs that block the IDE, reports each as a `dialog` event, and closes those that
 * the code opened. A person may work in the same IDE, so their dialogs stay open.
 */
internal class DialogWatch(private val context: RedvigContext) : AutoCloseable {
    private val mode = context.arguments["dialogs"]
    private val on = mode != "allow" && !ApplicationManager.getApplication().isHeadlessEnvironment
    private val disposable = Disposer.newDisposable("redvig dialogs")
    private val reported = HashSet<Dialog>()

    /** When a person last pressed a key or a mouse button in the IDE. */
    @Volatile
    private var input: TimeSource.Monotonic.ValueTimeMark? = null

    init {
        if (on) {
            // Not an AWTEventListener: that one does not see the keys that the IDE takes as shortcuts.
            IdeEventQueue.getInstance().addPreprocessor(IdeEventQueue.EventDispatcher { event ->
                if (event.id == KeyEvent.KEY_PRESSED || event.id == MouseEvent.MOUSE_PRESSED) {
                    input = TimeSource.Monotonic.markNow()
                }
                false
            }, disposable)
        }
    }

    override fun close() = Disposer.dispose(disposable)

    /** Nobody knows who opened these dialogs, so they are closed only when the agent asked for it. */
    suspend fun before() {
        if (!on || modalDialogs().isEmpty()) return
        if (mode != "close") {
            modalDialogs().forEach { report(it) }
            throw Stopped("ide: nothing ran, because a modal dialog was already open. A person may be using it. $HOW")
        }
        if (!closeAll()) throw Stopped("ide: nothing ran, because a modal dialog could not be closed")
    }

    /** Cancels [run] if a dialog opened while it ran. Returns what happened, or null if there is no dialog. */
    suspend fun stop(run: Job): String? {
        if (!on || modalDialogs().isEmpty()) return null
        // First: the code must not go on as if somebody had answered the dialog.
        run.cancel()
        // It may be up to a second old, and a slow dialog appears some seconds after the click.
        if (input?.let { it.elapsedNow() < 5.seconds } == true) {
            modalDialogs().forEach { report(it) }
            return "ide: stopped, because a modal dialog opened. It is still open: somebody was using the IDE. " +
                "The code may go on when it closes. $HOW"
        }
        return if (closeAll()) {
            "ide: stopped, because a modal dialog opened while the code ran; it was cancelled. " +
                "If the code needs the dialog, use `ide run --dialogs allow`"
        } else {
            "ide: stopped, because a modal dialog opened while the code ran; it could not be closed"
        }
    }

    /** Closing one can open the next, as when it asks whether to drop the changes. */
    private suspend fun closeAll(): Boolean {
        repeat(10) {
            val dialog = modalDialogs().firstOrNull() ?: return true
            report(dialog)
            onEdt {
                logger<DialogWatch>().warn("redvig closes the dialog '${dialog.title}'")
                val wrapper = (dialog as? DialogWrapperDialog)?.dialogWrapper
                if (wrapper != null) wrapper.close(DialogWrapper.CANCEL_EXIT_CODE, ExitActionType.CANCEL) else dialog.dispose()
            } ?: return false
            delay(200.milliseconds)
        }
        return modalDialogs().isEmpty()
    }

    private suspend fun report(dialog: Dialog) {
        if (!reported.add(dialog)) return
        val content = onEdt { content(dialog) }.orEmpty()
        context.send("dialog", "modal dialog \"${dialog.title.orEmpty()}\"$content")
    }
}

/**
 * The ones that wait for an answer, the topmost first. A progress dialog is not among them: it ends on
 * its own. Needs no event thread, which may be busy.
 */
private fun modalDialogs(): List<Dialog> = Window.getWindows().filterIsInstance<Dialog>()
    .filter { it.isShowing && it.isModal && (it as? DialogWrapperDialog)?.dialogWrapper?.isModalProgress != true }
    .sortedByDescending { dialog -> generateSequence<Window>(dialog) { it.owner }.count() }

/** Runs [action] even while a dialog is open. Null when it fails or the event thread does not answer. */
private suspend fun <T : Any> onEdt(action: () -> T): T? = withTimeoutOrNull(5.seconds) {
    suspendCancellableCoroutine { answer ->
        ApplicationManager.getApplication().invokeLater({
            if (answer.isActive) {
                val result = runCatching(action).onFailure { logger<DialogWatch>().warn("A dialog failed", it) }
                answer.resume(result.getOrNull())
            }
        }, ModalityState.any())
    }
}

/** The texts and buttons of a dialog, but nothing that somebody typed into it. */
private fun content(dialog: Dialog): String {
    val texts = LinkedHashSet<String>()
    val buttons = LinkedHashSet<String>()
    fun visit(component: Component) {
        if (!component.isVisible) return
        when (component) {
            is JButton -> buttons += plain(component.text)
            is AbstractButton -> texts += plain(component.text)
            is JLabel -> texts += plain(component.text)
            is JTextComponent -> if (!component.isEditable) texts += component.document.run { getText(0, length) }.trim()
        }
        if (component is Container) component.components.forEach(::visit)
    }
    visit(dialog)
    texts -= dialog.title.orEmpty() // IntelliJ often draws it inside the dialog.
    val text = StringUtil.first(texts.filter { it.isNotEmpty() }.joinToString("\n"), 1000, true)
    val names = buttons.filter { it.isNotEmpty() }
    return (text.lines().filter { it.isNotBlank() } + listOfNotNull(names.takeIf { it.isNotEmpty() }?.let { "[${it.joinToString("] [")}]" }))
        .joinToString("") { "\n  $it" }
}

private fun plain(text: String?): String = when {
    text == null -> ""
    text.startsWith("<html", ignoreCase = true) -> StringUtil.unescapeXmlEntities(StringUtil.removeHtmlTags(text)).trim()
    else -> text.trim()
}
