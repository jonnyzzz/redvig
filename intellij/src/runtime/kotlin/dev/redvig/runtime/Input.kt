/* Copyright 2025-2026 Eugene Petrenko (mcp@jonnyzzz.com); Copyright 2025-2026 JetBrains. Use of this source code is governed by the Apache 2.0 license. */
// Adapted for redvig from MCP Steroid v0.102 (VisionService.kt).
package dev.redvig.runtime

import com.intellij.ide.IdeEventQueue
import dev.redvig.intellij.api.RedvigContext
import java.awt.AWTEvent
import java.awt.Component
import java.awt.Dialog
import java.awt.KeyboardFocusManager
import java.awt.Point
import java.awt.Window
import java.awt.event.KeyEvent
import java.awt.event.MouseEvent
import javax.swing.SwingUtilities
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

/** Sends keys and clicks to the window `window`, as `sequence` says. */
class SendInput : Action() {
    override suspend fun act(context: RedvigContext) {
        val steps = parseInput(context.arguments.getValue("sequence"))
        val id = context.arguments.getValue("window")
        val target = onEventThread { target(id).also { activate(it.window) } }
        val keyboard = Keyboard(target.component)
        try {
            for (step in steps) {
                // Each time, because a step can open one.
                onEventThread { refusePersonal(target.window) }
                when (step) {
                    is Step.Delay -> delay(step.ms)
                    is Step.Stick -> dispatching { keyboard.stick(step.keyCode) }
                    is Step.Press -> dispatching { keyboard.press(step) }
                    is Step.Type -> dispatching { keyboard.type(step.text) }
                    is Step.Click -> dispatching { click(target.component, step, keyboard.held()) }
                }
            }
        } finally {
            // Also when the caller went away: a key must not stay down in the IDE.
            withContext(NonCancellable) { dispatching { keyboard.release() } }
        }
        context.send("output", "sent ${steps.size} ${if (steps.size == 1) "step" else "steps"} to $id")
    }
}

/** Keys and clicks go to the modal dialog in front, whatever window they are for. */
private fun refusePersonal(window: Window) {
    val question = (modalDialogs() + window).firstOrNull { it.isShowing && isPersonal(it) } ?: return
    // Some IDEs have the title only inside the dialog.
    val title = (question as? Dialog)?.title?.takeIf { it.isNotBlank() }?.let { "\"${oneLine(it)}\"" } ?: "the open dialog"
    throw Failure("the rest was not sent: only the user may answer $title. Ask the user to do it in the IDE")
}

private val detached = CoroutineScope(SupervisorJob())

/**
 * Handles events on the event thread. When one opens a modal dialog, its handling ends only when the
 * dialog closes, so that is not waited for: later steps can then go to the dialog.
 */
private suspend fun dispatching(block: () -> Unit) {
    val events = detached.async(eventThread) { block() }
    // This runs after the events, or in the event loop of a dialog that they opened.
    onEventThread { }
    if (events.isCompleted) events.await()
}

private fun send(event: AWTEvent) = IdeEventQueue.getInstance().dispatchEvent(event)

/** Gives the focus to the window of [component], unless it or one of its popups and dialogs has it. */
private fun activate(component: Component) {
    val window = component as? Window ?: SwingUtilities.getWindowAncestor(component) ?: return
    val focused = KeyboardFocusManager.getCurrentKeyboardFocusManager().focusedWindow
    if (window !in generateSequence(focused) { it.owner }) {
        window.toFront()
        window.requestFocus()
    }
}

private class Keyboard(private val root: Component) {
    private val stuck = LinkedHashSet<Int>()

    fun held(): Set<Modifier> = Modifier.entries.filter { it.keyCode in stuck }.toSet()

    /** Keys go to the component that has the focus, for example after a click. The root would take it away. */
    private fun focused(): Component {
        val owner = KeyboardFocusManager.getCurrentKeyboardFocusManager().focusOwner ?: return root
        activate(owner)
        return owner
    }

    private fun key(to: Component, id: Int, code: Int, char: Char, modifiers: Set<Modifier>) =
        send(KeyEvent(to, id, System.currentTimeMillis(), mask(modifiers), code, char))

    fun stick(code: Int) {
        if (stuck.add(code)) key(focused(), KeyEvent.KEY_PRESSED, code, KeyEvent.CHAR_UNDEFINED, held())
    }

    fun press(step: Step.Press) {
        val to = focused()
        val all = held() + step.modifiers
        val extra = (step.modifiers - held()).toList()
        val none = KeyEvent.CHAR_UNDEFINED
        extra.forEachIndexed { i, m -> key(to, KeyEvent.KEY_PRESSED, m.keyCode, none, held() + extra.take(i + 1)) }
        key(to, KeyEvent.KEY_PRESSED, step.keyCode, none, all)
        key(to, KeyEvent.KEY_RELEASED, step.keyCode, none, all)
        extra.asReversed().forEachIndexed { i, m -> key(to, KeyEvent.KEY_RELEASED, m.keyCode, none, all - extra.takeLast(i + 1).toSet()) }
    }

    fun type(text: String) {
        val to = focused()
        text.forEach { key(to, KeyEvent.KEY_TYPED, KeyEvent.VK_UNDEFINED, it, held()) }
    }

    fun release() {
        val to = focused()
        while (stuck.isNotEmpty()) {
            val code = stuck.last()
            stuck.remove(code)
            key(to, KeyEvent.KEY_RELEASED, code, KeyEvent.CHAR_UNDEFINED, held())
        }
    }
}

private fun mask(modifiers: Set<Modifier>) = modifiers.fold(0) { mask, m -> mask or m.mask }

private fun click(root: Component, step: Step.Click, held: Set<Modifier>) {
    val point = if (step.onScreen) {
        Point(step.x, step.y).also { SwingUtilities.convertPointFromScreen(it, root) }
    } else {
        Scale.of(root.size).toComponent(step.x, step.y)
    }
    activate(root)
    // To the window, as from the operating system: it finds the component, which then takes the focus.
    val window = root as? Window ?: SwingUtilities.getWindowAncestor(root)
    val at = SwingUtilities.convertPoint(root, point, window)
    val modifiers = mask(held + step.modifiers)
    for (id in listOf(MouseEvent.MOUSE_PRESSED, MouseEvent.MOUSE_RELEASED, MouseEvent.MOUSE_CLICKED)) {
        // The button is still down in the mask of a press only.
        val down = if (id == MouseEvent.MOUSE_PRESSED) MouseEvent.getMaskForButton(step.button) else 0
        val popup = id == MouseEvent.MOUSE_PRESSED && step.button == MouseEvent.BUTTON3
        send(MouseEvent(window, id, System.currentTimeMillis(), modifiers or down, at.x, at.y, 1, popup, step.button))
    }
}
