package dev.redvig.intellij

import java.nio.file.Files
import java.nio.file.attribute.PosixFilePermissions
import kotlin.io.path.exists
import kotlin.io.path.listDirectoryEntries
import kotlin.io.path.name
import kotlin.io.path.readText
import kotlin.io.path.writeText
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class MarkerFileTest {
    private val directory = Files.createTempDirectory("redvig-markers").resolve("ide")
    private val pid = ProcessHandle.current().pid()

    @Test
    fun `writes the file for this pid, readable by the owner only`() {
        val marker = MarkerFile(directory, pid)
        marker.write("""{"a":1}""")
        assertEquals(directory.resolve("$pid.json"), marker.file)
        assertEquals("""{"a":1}""", marker.file.readText())
        assertEquals(listOf("$pid.json"), directory.listDirectoryEntries().map { it.name })
        if ("posix" in marker.file.fileSystem.supportedFileAttributeViews()) {
            assertEquals("rw-------", PosixFilePermissions.toString(Files.getPosixFilePermissions(marker.file)))
            assertEquals("rwx------", PosixFilePermissions.toString(Files.getPosixFilePermissions(directory)))
        }
    }

    @Test
    fun `rewrites and deletes`() {
        val marker = MarkerFile(directory, pid)
        marker.write("1")
        marker.write("2")
        assertEquals("2", marker.file.readText())
        marker.delete()
        assertFalse(marker.file.exists())
    }

    @Test
    fun `deletes files of processes that are gone and keeps the rest`() {
        Files.createDirectories(directory)
        val gone = directory.resolve("${Long.MAX_VALUE}.json").apply { writeText("{}") }
        val goneTmp = directory.resolve("${Long.MAX_VALUE}.json.tmp").apply { writeText("{") }
        val goneSocket = directory.resolve("${Long.MAX_VALUE}.sock").apply { writeText("") }
        val other = directory.resolve("notes.txt").apply { writeText("keep") }
        MarkerFile(directory, pid).write("{}")
        assertFalse(gone.exists())
        assertFalse(goneTmp.exists())
        assertFalse(goneSocket.exists())
        assertTrue(other.exists())
    }
}
