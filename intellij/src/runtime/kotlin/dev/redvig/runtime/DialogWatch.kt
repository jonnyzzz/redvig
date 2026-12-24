/*
 * Adapted from DialogWindowsLookup and DialogKiller of mcp-steroid 0.102 (devrig).
 * Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0.
 */
package dev.redvig.runtime

import com.intellij.openapi.application.ApplicationManager
import com.intellij.openapi.application.ModalityState
import com.intellij.openapi.diagnostic.logger
import com.intellij.openapi.ui.DialogWrapper
import com.intellij.openapi.ui.DialogWrapperDialog
import com.intellij.openapi.ui.ExitActionType
import com.intellij.openapi.util.text.StringUtil
import dev.redvig.intellij.api.RedvigContext
import java.awt.Component
import java.awt.Container
import java.awt.Dialog
import java.awt.Window
import javax.swing.AbstractButton
import javax.swing.JButton
import javax.swing.JLabel
import javax.swing.text.JTextComponent
import kotlin.coroutines.resume
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withTimeoutOrNull
import kotlin.streams.asSequence

/** For these a person must decide, even when the code caused them. Words, because the dialogs differ by IDE. */
private val PERSONAL = Regex("agreement|eula|gdpr|privacy|consent|licen[sc]e|trust|onboarding|firstrun|import.*config", RegexOption.IGNORE_CASE)

/** The same by title, for dialogs of a general class. Narrower: a project can have any words in its titles. */
private val PERSONAL_TITLE = Regex("^trust\\b|user agreement|data sharing|^(manage )?(licenses|subscriptions)$", RegexOption.IGNORE_CASE)

internal fun isPersonal(className: String, title: String?) =
    PERSONAL.containsMatchIn(className) || PERSONAL_TITLE.containsMatchIn(title.orEmpty().trim())

/** Whether only the user may answer this window. */
internal fun isPersonal(window: Window): Boolean {
    val wrapper = (window as? DialogWrapperDialog)?.dialogWrapper
    return isPersonal((wrapper ?: window).javaClass.name, (window as? Dialog)?.title)
}

private const val ASK = "Ask the user to answer it in the IDE, and then run the code again"

/**
 * Finds the modal dialogs that block the IDE, and reports each as a `dialog` event. It closes only those
 * that the code itself opened; all others are for the user to answer.
 */
internal class DialogWatch(private val context: RedvigContext) {
    private val on = context.arguments["dialogs"] != "allow" && !ApplicationManager.getApplication().isHeadlessEnvironment
    private val reported = HashSet<Dialog>()

    suspend fun before() {
        if (!on || modalDialogs().isEmpty()) return
        modalDialogs().forEach { report(it) }
        throw Stopped("ide: nothing ran, because a modal dialog is open in the IDE. $ASK")
    }

    /** Cancels [run] if a dialog opened while it ran. Returns what happened, or null if there is no dialog. */
    suspend fun stop(run: Job): String? {
        if (!on || modalDialogs().isEmpty()) return null
        // First: the code must not go on as if somebody had answered the dialog.
        run.cancel()
        // Closing one can open the next, as when it asks whether to drop the changes.
        repeat(10) {
            val dialogs = modalDialogs()
            if (dialogs.isEmpty()) {
                return "ide: stopped, because the code opened a modal dialog; the dialog was cancelled. " +
                    "If the code handles the dialog itself, use `ide run --allow-dialogs`"
            }
            dialogs.forEach { report(it) }
            if (onEdt { closeOwn(dialogs) } != true) return left()
            delay(200.milliseconds)
        }
        return left()
    }

    private fun left() = "ide: stopped, because a modal dialog opened in the IDE. It is still open. $ASK"

    private suspend fun report(dialog: Dialog) {
        if (!reported.add(dialog)) return
        val content = onEdt { content(dialog) }.orEmpty()
        context.send("dialog", "modal dialog \"${dialog.title.orEmpty()}\"$content")
    }
}

/** Closes the only dialog if the code opened it. With several, the stack does not tell which is whose. */
private fun closeOwn(dialogs: List<Dialog>): Boolean {
    val dialog = dialogs.single().takeIf { modalDialogs() == dialogs } ?: return false
    val wrapper = (dialog as? DialogWrapperDialog)?.dialogWrapper
    if (isPersonal(dialog) || !openedByCode()) return false
    logger<DialogWatch>().info("redvig cancels the dialog '${dialog.title}' of the code that it runs")
    if (wrapper != null) wrapper.close(DialogWrapper.CANCEL_EXIT_CODE, ExitActionType.CANCEL) else dialog.dispose()
    return true
}

/**
 * Whether the code of this run called for the innermost open dialog. `Dialog.show` of a modal dialog
 * handles events until it closes, so it and its callers are on the stack of the event thread, where this
 * runs. What is below the event that led to the dialog did not open it.
 */
private fun openedByCode(): Boolean = StackWalker.getInstance(StackWalker.Option.RETAIN_CLASS_REFERENCE).walk { frames ->
    val callers = frames.asSequence()
        .dropWhile { it.declaringClass != Dialog::class.java || it.methodName != "show" }
        .takeWhile { it.methodName != "dispatchEvent" && it.className != "java.awt.EventDispatchThread" }
        .toList()
    // The JARs of each request have a class loader of their own.
    callers.any { it.declaringClass.classLoader === DialogWatch::class.java.classLoader } &&
        callers.none { PERSONAL.containsMatchIn(it.className) }
}

/**
 * The ones that wait for an answer. A progress dialog is not among them: it ends on
 * its own. Needs no event thread, which may be busy.
 */
internal fun modalDialogs(): List<Dialog> = Window.getWindows().filterIsInstance<Dialog>()
    .filter { it.isShowing && it.isModal && (it as? DialogWrapperDialog)?.dialogWrapper?.isModalProgress != true }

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
internal fun content(dialog: Dialog): String {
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
