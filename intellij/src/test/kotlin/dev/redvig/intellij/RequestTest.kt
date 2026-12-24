package dev.redvig.intellij

import java.nio.file.Files
import java.nio.file.Path
import kotlin.io.path.listDirectoryEntries
import kotlin.io.path.readBytes
import kotlin.io.path.readText
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

class RequestTest {
    private val signer = Signer()
    private val pid = ProcessHandle.current().pid()
    private var now = System.currentTimeMillis()
    private val reader = RequestReader(listOf(Signer().keys.public, signer.keys.public), pid) { now }
    private val jar = "a jar".toByteArray()

    private fun rejected(why: String, request: ByteArray) {
        val directory = Files.createTempDirectory("redvig-request")
        try {
            val input = request.inputStream()
            reader.read(input).readJars(input, directory)
        } catch (e: Rejected) {
            assertTrue(e.message, why in e.message!!)
            assertEquals(emptyList<Path>(), directory.listDirectoryEntries())
            return
        }
        fail("accepted, but expected: $why")
    }

    @Test
    fun `accepts a request of any trusted key`() {
        val input = signer.request("a.B", jar, arguments = "arg.project=x%20y%0A\n").inputStream()
        val request = reader.read(input)
        assertEquals("a.B", request.className)
        assertEquals(mapOf("project" to "x y\n"), request.arguments)
        assertArrayEquals(jar, request.readJars(input, Files.createTempDirectory("redvig-request")).single().readBytes())
    }

    @Test
    fun `rejects what is not signed by a trusted key`() {
        rejected("not from a trusted key", Signer().request("a.B", jar))
        rejected("not from a trusted key", signer.request("a.B", jar, changeHeader = { it[it.size - 1] = '0'.code.toByte() }))
        rejected("not a redvig request", ByteArray(200))
    }

    @Test
    fun `rejects a JAR other than the signed one`() {
        rejected("does not match its signed hash", signer.request("a.B", jar, sent = "a jaR".toByteArray()))
    }

    @Test
    fun `rejects a request for another process`() {
        rejected("another process", signer.request("a.B", jar, pid = pid + 1))
    }

    @Test
    fun `rejects an old request and a repeated one`() {
        rejected("too old", signer.request("a.B", jar, time = now - RequestReader.WINDOW_MS - 1))
        rejected("too old", signer.request("a.B", jar, time = now + RequestReader.WINDOW_MS + 1))
        val request = signer.request("a.B", jar, time = now)
        reader.read(request.inputStream())
        rejected("used before", request)
        // The nonce may be forgotten only when the time alone rejects the request.
        now += RequestReader.WINDOW_MS
        rejected("used before", request)
        now += 1
        rejected("too old", request)
    }

    @Test
    fun `the plugin has the four release keys`() {
        val release = RequestReader.parseKeys(Path.of(System.getProperty("redvig.test.keys")).readText())
        assertEquals(4, release.toSet().size)
        assertEquals(release, RequestReader.builtInKeys().take(4))
    }
}
