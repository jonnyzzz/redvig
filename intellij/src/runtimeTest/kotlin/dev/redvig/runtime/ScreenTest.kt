package dev.redvig.runtime

import java.awt.Color
import java.awt.Dimension
import java.awt.Point
import java.awt.event.KeyEvent
import java.awt.event.MouseEvent
import javax.swing.JButton
import javax.swing.JLabel
import javax.swing.JPanel
import javax.swing.JPasswordField
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class ScreenTest {
    @Test
    fun `steps are separated by lines and by commas before a step`() {
        val steps = parseInput("press:ctrl+Shift+A, type:hello, world # a comment\nclick:CTRL+Right@120, 200,\ndelay:5,stick:ALT")
        assertEquals(
            listOf(
                Step.Press(KeyEvent.VK_A, setOf(Modifier.CTRL, Modifier.SHIFT)),
                Step.Type("hello, world"),
                Step.Click(MouseEvent.BUTTON3, setOf(Modifier.CTRL), 120, 200, onScreen = false),
                Step.Delay(5),
                Step.Stick(KeyEvent.VK_ALT),
            ),
            steps,
        )
    }

    @Test
    fun `keys and points have other forms`() {
        val keys = parseInput("press:esc\npress:PgDn\npress:F4\npress:/").map { (it as Step.Press).keyCode }
        assertEquals(listOf(KeyEvent.VK_ESCAPE, KeyEvent.VK_PAGE_DOWN, KeyEvent.VK_F4, KeyEvent.VK_SLASH), keys)
        val left = Step.Click(MouseEvent.BUTTON1, emptySet(), 1, 2, onScreen = false)
        assertEquals(listOf(left, left.copy(onScreen = true)), parseInput("click:left@screenshot:1,2, click:LMB@screen:1,2"))
    }

    @Test
    fun `a wrong step fails before anything is sent`() {
        for (bad in listOf("", "# none", "press", "press:", "press:HYPER+A", "press:NOKEY", "jump:1", "delay:-1", "click:Left", "click:Left@1", "click:Left@-1,2", "click:Left@tag:x", "click:Up@1,2")) {
            assertThrows(bad, Failure::class.java) { parseInput(bad) }
        }
    }

    @Test
    fun `a large window gets a smaller image, and its points lead back`() {
        val small = Scale.of(Dimension(1200, 800))
        assertEquals(Dimension(1200, 800), small.image)
        assertEquals(Point(7, 9), small.toComponent(7, 9))

        val large = Scale.of(Dimension(4000, 1000))
        assertEquals(Dimension(2000, 500), large.image)
        assertEquals(Point(3000, 200), large.toComponent(1500, 100))
        assertEquals(Point(1500, 100), large.toImage(Point(3000, 200)))
        assertEquals(Point(3999, 999), large.toComponent(9000, 9000))

        val panel = JPanel().apply { size = Dimension(4000, 1000); background = Color.RED }
        val image = paint(panel)
        assertEquals(2000 to 500, image.width to image.height)
        assertEquals(Color.RED.rgb, image.getRGB(1000, 250))
    }

    @Test
    fun `components have the point to click`() {
        fun <T : java.awt.Component> T.at(x: Int, y: Int, w: Int, h: Int) = apply { setBounds(x, y, w, h) }
        val inner = JPanel(null).at(100, 50, 200, 100)
        inner.add(JButton("Run\n it").at(10, 10, 40, 20))
        inner.add(JButton("Cut").at(180, 0, 100, 20).apply { isEnabled = false })
        inner.add(JButton("Outside").at(500, 0, 10, 10))
        inner.add(JLabel("Hidden").at(0, 0, 10, 10).apply { isVisible = false })
        inner.add(JPasswordField("secret").at(0, 60, 50, 20).apply { name = "password" })
        inner.add(JLabel("<html><style>a { color: red }</style>Trust <b>it</b>?").at(0, 80, 20, 20))
        val root = JPanel(null).at(0, 0, 800, 600)
        root.add(inner)

        val lines = describe(root, Scale.of(root.size))
        assertEquals(
            listOf(
                "JButton \"Run it\" @130,70",
                "JButton \"Cut\" @290,60 disabled",
                "JPasswordField \"password\" @125,120",
                "JLabel \"Trust it?\" @110,140",
            ),
            lines.map { it.trim() },
        )
    }

    @Test
    fun `some questions are only for the user`() {
        val general = "com.intellij.openapi.ui.messages.MessageDialog"
        for (title in listOf("Trust and Open Project 'three'?", "JetBrains User Agreement", "Data Sharing", "Licenses", "Manage Subscriptions")) {
            assertTrue(title, isPersonal(general, title))
        }
        for (title in listOf("Rename", "Edit License Header", "New Trust Store", "", null)) {
            assertTrue("$title", !isPersonal(general, title))
        }
        assertTrue(isPersonal("com.intellij.ide.gdpr.Agreement", null))
    }

    @Test
    fun `a long list of components is cut`() {
        val root = JPanel(null).apply { setSize(100, 100) }
        repeat(1000) { root.add(JLabel("label $it").apply { setSize(10, 10) }) }
        val lines = describe(root, Scale.of(root.size))
        assertTrue(lines.last(), lines.last() == "... and 600 more" && lines.size == 401)
    }
}
