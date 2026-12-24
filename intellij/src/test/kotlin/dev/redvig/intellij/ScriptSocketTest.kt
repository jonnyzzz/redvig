package dev.redvig.intellij

import java.net.StandardProtocolFamily
import java.net.UnixDomainSocketAddress
import java.nio.ByteBuffer
import java.nio.channels.Channels
import java.nio.channels.SocketChannel
import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.attribute.PosixFilePermissions
import kotlin.io.path.exists
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds

private const val HEARTBEAT = """{"type":"heartbeat","text":""}"""
private const val DONE = """{"type":"done","text":""}"""
private const val SCRIPTS = "dev.redvig.intellij.testScripts"

class ScriptSocketTest {
    private val signer = Signer()
    private val scope = CoroutineScope(SupervisorJob())
    // Not the test's own directory: a socket path has room for about 100 bytes.
    private val directory = Files.createTempDirectory(Path.of("/tmp"), "redvig-")
    private val socket = ScriptSocket(
        directory.resolve("s"),
        RequestReader(listOf(signer.keys.public), ProcessHandle.current().pid()),
        scope,
        directory,
        { ScriptSocketTest::class.java.classLoader },
        heartbeat = 100.milliseconds,
    )
    private val jar = Files.readAllBytes(Path.of(System.getProperty("redvig.test.scripts")))

    @After
    fun tearDown() {
        socket.close()
        scope.cancel()
        assertFalse(socket.path.exists())
        directory.toFile().deleteRecursively()
    }

    private fun connect(request: ByteArray): SocketChannel =
        SocketChannel.open(StandardProtocolFamily.UNIX).apply {
            connect(UnixDomainSocketAddress.of(socket.path))
            val bytes = ByteBuffer.wrap(request)
            while (bytes.hasRemaining()) write(bytes)
        }

    private fun events(request: ByteArray): List<String> =
        connect(request).use { Channels.newInputStream(it).bufferedReader().readLines() }

    private fun run(name: String, arguments: String = "") =
        events(signer.request("$SCRIPTS.$name", jar, arguments = arguments)).filter { it != HEARTBEAT }

    @Test
    fun `only the owner can connect`() {
        assertEquals("rw-------", PosixFilePermissions.toString(Files.getPosixFilePermissions(socket.path)))
    }

    @Test
    fun `streams output, then done`() {
        val hello = """{"type":"output","text":"hello"}"""
        assertEquals(listOf(hello, """{"type":"output","text":"name=a b"}""", DONE), run("Hello", "arg.name=a+b\n"))
    }

    @Test
    fun `runs nothing without a trusted signature`() {
        // Larger than the socket's buffer: the caller is still sending when it is rejected.
        val answer = events(Signer().request("$SCRIPTS.Hello", jar + ByteArray(4_000_000)))
        assertEquals("""{"type":"rejected","text":"the signature is not from a trusted key"}""", answer.single())
    }

    @Test
    fun `reports an exception as the last event`() {
        val events = run("Fails")
        assertEquals(2, events.size)
        assertEquals("""{"type":"output","text":"before"}""", events[0])
        assertTrue(events[1], events[1].startsWith("""{"type":"error","text":"java.lang.IllegalStateException: boom\n"""))
    }

    @Test
    fun `reports a class that is missing or not an entry`() {
        assertTrue("ClassNotFoundException" in run("Missing").single())
        assertTrue("ClassCastException" in run("NotAnEntry").single())
    }

    @Test
    fun `sends heartbeats while the code runs`() {
        val events = events(signer.request("$SCRIPTS.Sleeps", jar))
        assertTrue(events.toString(), events.size >= 3)
        assertEquals(events.toString(), listOf(HEARTBEAT), events.dropLast(1).distinct())
        assertEquals(DONE, events.last())
    }

    @Test
    fun `cancels the code when the caller disconnects`() {
        connect(signer.request("$SCRIPTS.Hangs", jar)).use {
            val lines = Channels.newInputStream(it).bufferedReader()
            while (true) {
                val line = lines.readLine() ?: error("The stream ended before the code printed")
                if ("waiting" in line) break
            }
        }
        val deadline = System.nanoTime() + 10.seconds.inWholeNanoseconds
        while (System.getProperty("redvig.test.hangs.cancelled") == null) {
            assertTrue("The code was not cancelled", System.nanoTime() < deadline)
            Thread.sleep(50)
        }
    }
}
