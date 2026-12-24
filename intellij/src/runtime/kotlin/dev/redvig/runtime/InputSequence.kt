/* Copyright 2025-2026 Eugene Petrenko (mcp@jonnyzzz.com); Copyright 2025-2026 JetBrains. Use of this source code is governed by the Apache 2.0 license. */
// Adapted for redvig from MCP Steroid v0.102 (InputSequence.kt).
package dev.redvig.runtime

import java.awt.event.InputEvent
import java.awt.event.KeyEvent
import java.awt.event.MouseEvent

internal enum class Modifier(val keyCode: Int, val mask: Int) {
    ALT(KeyEvent.VK_ALT, InputEvent.ALT_DOWN_MASK),
    CTRL(KeyEvent.VK_CONTROL, InputEvent.CTRL_DOWN_MASK),
    SHIFT(KeyEvent.VK_SHIFT, InputEvent.SHIFT_DOWN_MASK),
    META(KeyEvent.VK_META, InputEvent.META_DOWN_MASK),
}

internal sealed interface Step {
    data class Delay(val ms: Long) : Step

    /** Holds a key until the end of the sequence. */
    data class Stick(val keyCode: Int) : Step
    data class Press(val keyCode: Int, val modifiers: Set<Modifier>) : Step
    data class Type(val text: String) : Step

    /** At a point of the screenshot, or of the screen with [onScreen]. [button] is a `MouseEvent.BUTTON*`. */
    data class Click(val button: Int, val modifiers: Set<Modifier>, val x: Int, val y: Int, val onScreen: Boolean) : Step
}

/** Reads steps of the form `kind:value`, separated by lines or commas. `#` starts a comment. */
internal fun parseInput(sequence: String): List<Step> {
    val steps = sequence.lineSequence()
        .flatMap { it.substringBefore('#').split(SEPARATOR) }
        .map { it.trim().removeSuffix(",").trim() }
        .filter { it.isNotEmpty() }
        .map(::parseStep)
        .toList()
    if (steps.isEmpty()) throw Failure("the input sequence is empty")
    return steps
}

/** Only a comma before the next step: others belong to the text or to the point. */
private val SEPARATOR = Regex(""",(?=\s*\p{L}+\s*:)""")

private fun parseStep(step: String): Step {
    fun bad(why: String): Nothing = throw Failure("bad input step '$step': $why")
    fun key(name: String) = keyCode(name) ?: bad("unknown key $name")
    fun modifiers(names: List<String>) = names.map { name ->
        when (name.uppercase()) {
            "ALT" -> Modifier.ALT
            "CTRL", "CONTROL" -> Modifier.CTRL
            "SHIFT" -> Modifier.SHIFT
            "META", "CMD", "COMMAND" -> Modifier.META
            else -> bad("unknown modifier $name")
        }
    }.toSet()

    val value = step.substringAfter(':', "").trim()
    if (value.isEmpty()) bad("expected kind:value")
    val parts = value.substringBefore('@').split('+').map { it.trim() }.filter { it.isNotEmpty() }
    return when (step.substringBefore(':').trim().lowercase()) {
        "delay" -> Step.Delay(value.toLongOrNull()?.takeIf { it >= 0 } ?: bad("expected milliseconds"))
        "stick" -> Step.Stick(key(value))
        "press" -> {
            val keys = value.split('+').map { it.trim() }.filter { it.isNotEmpty() }
            Step.Press(key(keys.lastOrNull() ?: bad("no key")), modifiers(keys.dropLast(1)))
        }
        "type" -> Step.Type(value)
        "click" -> {
            val button = when (parts.lastOrNull()?.uppercase()) {
                "LEFT", "LMB" -> MouseEvent.BUTTON1
                "MIDDLE", "MMB" -> MouseEvent.BUTTON2
                "RIGHT", "RMB" -> MouseEvent.BUTTON3
                else -> bad("expected Left, Middle, or Right")
            }
            val at = value.substringAfter('@', "").trim().lowercase()
            val point = at.removePrefix("screen:").removePrefix("screenshot:").split(',').map { it.trim().toIntOrNull() }
            val (x, y) = point.takeIf { it.size == 2 } ?: bad("expected a point after @, as in click:Left@120,200")
            if (x == null || y == null || x < 0 || y < 0) bad("a point has two numbers, 0 or more")
            Step.Click(button, modifiers(parts.dropLast(1)), x, y, at.startsWith("screen:"))
        }
        else -> bad("expected click, press, type, stick, or delay")
    }
}

private val KEY_CODES: Map<String, Int> by lazy {
    KeyEvent::class.java.fields.filter { it.name.startsWith("VK_") }.associate { it.name.removePrefix("VK_") to it.getInt(null) }
}

private fun keyCode(name: String): Int? {
    val normal = when (val upper = name.trim().uppercase()) {
        "ESC" -> "ESCAPE"
        "DEL" -> "DELETE"
        "BACK", "BACKSPACE" -> "BACK_SPACE"
        "PGUP" -> "PAGE_UP"
        "PGDN" -> "PAGE_DOWN"
        "RETURN" -> "ENTER"
        "CTRL" -> "CONTROL"
        "CMD", "COMMAND" -> "META"
        else -> upper
    }
    KEY_CODES[normal]?.let { return it }
    return normal.singleOrNull()?.let { KeyEvent.getExtendedKeyCodeForChar(it.code) }?.takeIf { it != KeyEvent.VK_UNDEFINED }
}
