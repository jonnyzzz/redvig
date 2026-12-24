/* Copyright 2025-2026 Eugene Petrenko (mcp@jonnyzzz.com); Copyright 2025-2026 JetBrains. Use of this source code is governed by the Apache 2.0 license. */
// Adapted for redvig from MCP Steroid v0.102 (VisionService.kt, SwingComponentTreeProvider.kt).
package dev.redvig.runtime

import dev.redvig.intellij.api.RedvigContext
import java.awt.Component
import java.awt.Container
import java.awt.Dimension
import java.awt.Point
import java.awt.Rectangle
import java.awt.RenderingHints
import java.awt.image.BufferedImage
import java.io.ByteArrayOutputStream
import java.util.Base64
import javax.imageio.ImageIO
import javax.swing.AbstractButton
import javax.swing.JLabel
import javax.swing.JPasswordField
import javax.swing.text.JTextComponent
import kotlin.math.max
import kotlin.math.roundToInt

/**
 * Captures a window: `output` events with its ID and its components, and one `image` event, a PNG in base64.
 * Arguments: `window`, an ID, else the modal dialog in front, else the frame of `project`.
 */
class TakeScreenshot : Action() {
    override suspend fun act(context: RedvigContext) {
        val (image, lines) = onEventThread {
            val target = context.arguments["window"]?.let(::target) ?: default(context.arguments["project"])
            val component = target.component
            val image = paint(component)
            val head = "${target.describe()}  image ${image.width}x${image.height}"
            image to listOf(head, "components, with the point to click:") + describe(component, Scale.of(component.size))
        }
        val png = ByteArrayOutputStream()
        check(ImageIO.write(image, "png", png)) { "no PNG writer" }
        context.send("image", Base64.getEncoder().encodeToString(png.toByteArray()))
        lines.forEach { context.send("output", it) }
    }

    private fun default(project: String?): Target {
        val all = targets()
        return modalDialog()
            ?: all.firstOrNull { project != null && it.project?.locationHash == project }
            ?: all.firstOrNull().takeIf { project == null }
            ?: throw Failure("the project has no visible window; see `ide windows`")
    }
}

/**
 * Between a component and its image. Screenshots and input use the same one, so a point of the image is
 * the point to click. The image has logical pixels, and fewer when the component is too large.
 */
internal class Scale private constructor(private val size: Dimension, private val factor: Double) {
    val image: Dimension = Dimension(scaled(size.width), scaled(size.height))

    private fun scaled(length: Int) = (length * factor).roundToInt().coerceAtLeast(1)

    fun toImage(point: Point) = Point((point.x * factor).toInt(), (point.y * factor).toInt())

    /** Points outside the image become the nearest one inside. */
    fun toComponent(x: Int, y: Int) = Point(
        (x / factor).roundToInt().coerceIn(0, size.width - 1),
        (y / factor).roundToInt().coerceIn(0, size.height - 1),
    )

    companion object {
        /** Model providers reject or shrink larger images, and a shrunk one gives wrong points. */
        const val MAX_SIDE = 2000

        fun of(size: Dimension): Scale {
            if (size.width <= 0 || size.height <= 0) throw Failure("the window is empty")
            return Scale(size, minOf(1.0, MAX_SIDE.toDouble() / max(size.width, size.height)))
        }
    }
}

internal fun paint(component: Component): BufferedImage {
    val image = Scale.of(component.size).image
    val full = BufferedImage(component.width, component.height, BufferedImage.TYPE_INT_RGB)
    full.createGraphics().run {
        component.printAll(this)
        dispose()
    }
    if (image == component.size) return full
    return BufferedImage(image.width, image.height, BufferedImage.TYPE_INT_RGB).apply {
        createGraphics().run {
            setRenderingHint(RenderingHints.KEY_INTERPOLATION, RenderingHints.VALUE_INTERPOLATION_BICUBIC)
            drawImage(full, 0, 0, image.width, image.height, null)
            dispose()
        }
    }
}

private const val MAX_COMPONENTS = 400
private const val MAX_DEPTH = 64

/**
 * The visible components that have a text or a name, one per line, each with the point in the image to
 * click it at. A line is indented below the component that contains it.
 */
internal fun describe(root: Component, scale: Scale): List<String> {
    val lines = mutableListOf<String>()
    fun visit(component: Component, indent: Int, depth: Int) {
        val visible = visiblePart(component, root)
        if (visible.isEmpty) return
        val text = text(component)
        if (text != null) {
            val center = scale.toImage(Point(visible.centerX.toInt(), visible.centerY.toInt()))
            val disabled = if (component.isEnabled) "" else " disabled"
            lines += "  ".repeat(indent) + "${kind(component)} \"$text\" @${center.x},${center.y}$disabled"
        }
        if (component is Container && depth < MAX_DEPTH) {
            component.components.filter { it.isVisible }.forEach { visit(it, if (text == null) indent else indent + 1, depth + 1) }
        }
    }
    visit(root, 0, 0)
    val more = lines.size - MAX_COMPONENTS
    return if (more > 0) lines.take(MAX_COMPONENTS) + "... and $more more" else lines
}

/** In the coordinates of [root]; without what its parents cut off, as in a scrolled list. */
private fun visiblePart(component: Component, root: Component): Rectangle {
    var part = Rectangle(component.size)
    var current = component
    while (current !== root) {
        part.translate(current.x, current.y)
        current = current.parent ?: break
        part = part.intersection(Rectangle(current.size))
    }
    return part
}

private fun kind(component: Component): String =
    generateSequence<Class<*>>(component.javaClass) { it.superclass }.first { it.simpleName.isNotEmpty() }.simpleName

private fun text(component: Component): String? {
    val own = when (component) {
        is JPasswordField -> null
        is JLabel -> component.text
        is AbstractButton -> component.text
        is JTextComponent -> component.text
        else -> null
    }
    // Icon buttons of the IDE have their action's name here.
    val candidates = sequenceOf(own, runCatching { component.accessibleContext?.accessibleName }.getOrNull(), component.name)
    return candidates.filterNotNull().map { plain(it).take(120) }.firstOrNull { it.isNotEmpty() }
}

private val HTML = Regex("<style.*?</style>|<[^>]*>", RegexOption.DOT_MATCHES_ALL)

/** Of an editor, which has a whole file, only the start. */
private fun plain(text: String): String {
    val start = text.take(5000)
    return oneLine(if (start.trimStart().startsWith("<html", ignoreCase = true)) start.replace(HTML, "") else start)
}
