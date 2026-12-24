package dev.redvig.intellij

import com.intellij.openapi.project.Project
import java.net.Socket
import java.net.URI
import java.net.http.HttpClient
import java.net.http.HttpRequest
import java.net.http.HttpRequest.BodyPublishers
import java.net.http.HttpResponse.BodyHandlers
import java.nio.file.Files
import java.nio.file.Path
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds

private const val HEARTBEAT = """{"type":"heartbeat"}"""

class HttpApiTest {
    private val token = "secret-token"
    private val scope = CoroutineScope(SupervisorJob())
    private val api = HttpApi(
        backend = object : ApiBackend {
            override fun describe(): Map<String, Any?> = mapOf("projects" to listOf<Any>())
            override fun findProject(id: String): Project? = null
            override fun scriptParentClassLoader(): ClassLoader = HttpApiTest::class.java.classLoader
        },
        token = token,
        scope = scope,
        jarDirectory = Files.createTempDirectory("redvig-test-jars"),
        heartbeat = 100.milliseconds,
    )
    private val client = HttpClient.newHttpClient()
    private val scriptsJar = Path.of(System.getProperty("redvig.test.scripts"))

    @After
    fun tearDown() {
        api.close()
        scope.cancel()
    }

    private fun call(method: String, path: String, body: ByteArray? = null, auth: String? = "Bearer $token"): Pair<Int, String> {
        val request = HttpRequest.newBuilder(URI.create(api.url).resolve(path))
            .method(method, body?.let { BodyPublishers.ofByteArray(it) } ?: BodyPublishers.noBody())
            .apply { if (auth != null) header("Authorization", auth) }
            .build()
        val response = client.send(request, BodyHandlers.ofString())
        return response.statusCode() to response.body()
    }

    /** The events of one run, without heartbeats unless [heartbeats]. */
    private fun execute(className: String, heartbeats: Boolean = false): List<String> {
        val (status, body) = call("POST", "/execute?class=$className", Files.readAllBytes(scriptsJar))
        assertEquals(200, status)
        return body.lines().filter { it.isNotEmpty() && (heartbeats || it != HEARTBEAT) }
    }

    @Test
    fun `listens on loopback only`() {
        assertTrue(api.url, api.url.startsWith("http://127.0.0.1:"))
    }

    @Test
    fun `rejects a missing or wrong token`() {
        assertEquals(401, call("GET", "/ide", auth = null).first)
        assertEquals(401, call("GET", "/ide", auth = "Bearer wrong").first)
    }

    @Test
    fun `describes the IDE`() {
        assertEquals(200 to """{"projects":[]}""", call("GET", "/ide"))
    }

    @Test
    fun `rejects unknown endpoints and methods`() {
        assertEquals(404, call("GET", "/mcp").first)
        assertEquals(405, call("POST", "/ide", byteArrayOf()).first)
        assertEquals(405, call("GET", "/execute").first)
    }

    @Test
    fun `execute needs a class and an open project`() {
        assertEquals(400, call("POST", "/execute", byteArrayOf()).first)
        assertEquals(404, call("POST", "/execute?class=a.B&project=nope", byteArrayOf()).first)
    }

    @Test
    fun `execute streams output, then done`() {
        assertEquals(
            listOf(
                """{"type":"output","text":"hello"}""",
                """{"type":"output","text":"project=null"}""",
                """{"type":"done"}""",
            ),
            execute("dev.redvig.intellij.testScripts.Hello"),
        )
    }

    @Test
    fun `execute reports an exception as the last event`() {
        val events = execute("dev.redvig.intellij.testScripts.Fails")
        assertEquals("""{"type":"output","text":"before"}""", events[0])
        assertEquals(2, events.size)
        assertTrue(events[1], events[1].startsWith("""{"type":"error","message":"java.lang.IllegalStateException: boom","stacktrace":"""))
    }

    @Test
    fun `execute sends heartbeats while the script runs`() {
        val events = execute("dev.redvig.intellij.testScripts.Sleeps", heartbeats = true)
        assertTrue(events.toString(), events.size >= 3)
        assertEquals(events.toString(), listOf(HEARTBEAT), events.dropLast(1).distinct())
        assertEquals("""{"type":"done"}""", events.last())
    }

    @Test
    fun `execute cancels the script when the caller disconnects`() {
        val jar = Files.readAllBytes(scriptsJar)
        val url = URI.create(api.url)
        Socket(url.host, url.port).use { socket ->
            val head = "POST /execute?class=dev.redvig.intellij.testScripts.Hangs HTTP/1.1\r\n" +
                "Host: ${url.host}\r\nAuthorization: Bearer $token\r\nContent-Length: ${jar.size}\r\n\r\n"
            socket.getOutputStream().apply { write(head.toByteArray()); write(jar); flush() }
            val reader = socket.getInputStream().bufferedReader()
            while (true) {
                val line = reader.readLine() ?: error("The stream ended before the script printed")
                if (line.contains("waiting")) break
            }
        }
        val deadline = System.nanoTime() + 10.seconds.inWholeNanoseconds
        while (System.getProperty("redvig.test.hangs.cancelled") == null) {
            assertTrue("The script was not cancelled", System.nanoTime() < deadline)
            Thread.sleep(50)
        }
    }

    @Test
    fun `execute rejects a class that is not a script`() {
        val events = execute("dev.redvig.intellij.testScripts.NotAScript")
        assertTrue(events.single(), events.single().contains("does not implement dev.redvig.intellij.api.RedvigScript"))
    }

    @Test
    fun `execute reports a missing class`() {
        val events = execute("dev.redvig.intellij.testScripts.Missing")
        assertTrue(events.single(), events.single().contains("ClassNotFoundException"))
    }
}
