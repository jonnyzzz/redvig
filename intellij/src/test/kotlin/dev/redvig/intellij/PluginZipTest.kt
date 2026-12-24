package dev.redvig.intellij

import java.nio.file.Path
import java.util.zip.ZipFile
import java.util.zip.ZipInputStream
import kotlin.io.path.readText
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class PluginZipTest {
    private val zip = Path.of(System.getProperty("redvig.test.plugin"))

    @Test
    fun `holds one jar with plugin xml and only our classes`() {
        ZipFile(zip.toFile()).use { plugin ->
            val files = plugin.entries().asSequence().filter { !it.isDirectory }.map { it.name }.toList()
            assertEquals(listOf("redvig/lib/redvig.jar"), files)

            val entries = ZipInputStream(plugin.getInputStream(plugin.getEntry(files.single()))).use { jar ->
                generateSequence { jar.nextEntry }.map { it.name }.toList()
            }
            assertTrue(entries.toString(), "META-INF/plugin.xml" in entries)
            assertTrue(entries.toString(), "dev/redvig/intellij/api/RedvigEntry.class" in entries)
            val xml = ZipInputStream(plugin.getInputStream(plugin.getEntry(files.single()))).use { jar ->
                generateSequence { jar.nextEntry }.first { it.name == "META-INF/plugin.xml" }
                jar.readBytes().decodeToString()
            }
            val version = Path.of(System.getProperty("redvig.test.version")).readText()
            assertTrue(xml, "<version>$version</version>" in xml)
            assertTrue("the description names the socket, not a port", "socket" in xml && "127.0.0.1" !in xml)
            assertLegal(plugin, files.single())
            val foreign = entries.filter { it.endsWith(".class") && !it.startsWith("dev/redvig/") }
            assertEquals("classes the IDE already provides", emptyList<String>(), foreign)
        }
    }

    @Test
    fun `the module adds only the runtime`() {
        ZipFile(System.getProperty("redvig.test.module")).use { module ->
            assertEquals(
                setOf("redvig/lib/redvig.jar", "redvig-runtime.jar"),
                module.entries().asSequence().map { it.name }.toSet(),
            )
            assertLegal(module, "redvig-runtime.jar")
        }
    }

    /** Each JAR has our license and notice itself: it can travel without the archive. */
    private fun assertLegal(zip: ZipFile, name: String) {
        val found = ZipInputStream(zip.getInputStream(zip.getEntry(name))).use { jar ->
            generateSequence { jar.nextEntry }.associate { it.name to jar.readBytes().decodeToString() }
        }
        for (file in listOf("LICENSE", "NOTICE")) assertEquals(Path.of(file).readText(), found["META-INF/$file"])
    }
}
