/* Copyright 2025-2026 Eugene Petrenko (mcp@jonnyzzz.com); Copyright 2025-2026 JetBrains. Use of this source code is governed by the Apache 2.0 license. */
// Adapted for redvig from MCP Steroid v0.102 (WindowIdUtil.kt, ListWindowsToolHandler.kt).
package dev.redvig.runtime

import com.intellij.openapi.project.DumbService
import com.intellij.openapi.project.Project
import com.intellij.openapi.wm.WindowManager
import com.intellij.openapi.wm.ex.StatusBarEx
import dev.redvig.intellij.api.RedvigContext
import java.awt.Component
import java.awt.Dialog
import java.awt.Frame
import java.awt.KeyboardFocusManager
import java.awt.Window
import javax.swing.SwingUtilities

/** A window, and the component in it that a screenshot shows and that clicks are relative to. */
internal class Target(val window: Window, val component: Component, val project: Project?) {
    /** Names the window as long as it exists. */
    val id: String get() = "w-" + Integer.toHexString(System.identityHashCode(window))

    val title: String?
        get() = when (window) {
            is Frame -> window.title
            is Dialog -> window.title
            else -> null
        }

    val isModal: Boolean get() = window is Dialog && window.isModal

    /** One line: the ID, what it is, and its title. */
    fun describe(): String {
        val kind = when {
            isModal -> "modal dialog"
            window is Dialog -> "dialog"
            window is Frame -> "frame"
            else -> window.javaClass.simpleName.ifEmpty { "window" }
        }
        return "$id  $kind" + (title?.takeIf { it.isNotBlank() }?.let { "  \"${oneLine(it)}\"" } ?: "")
    }
}

internal fun oneLine(text: String): String = text.replace(Regex("\\s+"), " ").trim()

/** The visible windows, those of projects first. On the event thread only. */
internal fun targets(): List<Target> {
    val frames = WindowManager.getInstance().allProjectFrames.mapNotNull { frame ->
        SwingUtilities.getWindowAncestor(frame.component)?.let { Target(it, frame.component, frame.project) }
    }
    val known = frames.map { it.window }.toSet()
    return (frames + Window.getWindows().filter { it !in known }.map { Target(it, it, null) }).filter { it.window.isShowing }
}

internal fun target(id: String): Target =
    targets().firstOrNull { it.id == id } ?: throw Failure("no window $id is open; see `ide windows`")

/** The modal dialog in front that waits for an answer. */
internal fun modalDialog(): Target? {
    val active = KeyboardFocusManager.getCurrentKeyboardFocusManager().activeWindow
    val waiting = modalDialogs()
    val dialogs = targets().filter { it.window in waiting }
    return dialogs.firstOrNull { it.window == active } ?: dialogs.lastOrNull()
}

/** Prints the windows with their state, and the background tasks. */
class ListWindows : Action() {
    override suspend fun act(context: RedvigContext) {
        val lines = onEventThread {
            val active = KeyboardFocusManager.getCurrentKeyboardFocusManager().activeWindow
            targets().map { it.describe() + "  " + state(it, it.window == active) } + tasks()
        }
        lines.forEach { context.send("output", "  $it") }
    }

    private fun state(target: Target, active: Boolean): String {
        val project = target.project
        return listOfNotNull(
            target.window.bounds.let { "${it.width}x${it.height} at ${it.x},${it.y}" },
            "active".takeIf { active },
            project?.let { "project ${it.name}" },
            "opening".takeIf { project != null && !project.isInitialized },
            "indexing".takeIf { project != null && project.isInitialized && DumbService.isDumb(project) },
        ).joinToString(", ")
    }

    private fun tasks(): List<String> = WindowManager.getInstance().allProjectFrames.flatMap { frame ->
        (frame.statusBar as? StatusBarEx)?.backgroundProcessModels.orEmpty().map { (task, progress) ->
            val percent = if (progress.isIndeterminate()) null else "${(progress.getFraction() * 100).toInt()}%"
            val parts = listOf(task.title, progress.getText(), progress.getDetails(), percent, frame.project?.let { "project ${it.name}" })
            "task  " + parts.filterNot { it.isNullOrBlank() }.joinToString(", ") { oneLine(it!!) }
        }
    }
}
