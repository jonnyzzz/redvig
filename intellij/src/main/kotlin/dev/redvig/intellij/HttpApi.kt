package dev.redvig.intellij

import com.intellij.openapi.diagnostic.logger
import com.intellij.openapi.project.Project
import com.sun.net.httpserver.HttpExchange
import com.sun.net.httpserver.HttpServer
import dev.redvig.intellij.api.RedvigContext
import dev.redvig.intellij.api.RedvigScript
import java.io.IOException
import java.io.OutputStream
import java.lang.reflect.InvocationTargetException
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.URLClassLoader
import java.net.URLDecoder
import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.StandardCopyOption.REPLACE_EXISTING
import java.security.MessageDigest
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds

/** What the API needs from the IDE. The plugin implements it with IntelliJ; tests use a fake. */
internal interface ApiBackend {
    /** The body of `GET /ide`. */
    fun describe(): Map<String, Any?>

    /** The open project with this id (see [describe]), or null. */
    fun findProject(id: String): Project?

    /** The parent class loader for posted JARs: it must see the platform, every plugin, and this one. */
    fun scriptParentClassLoader(): ClassLoader
}

/**
 * The plugin's HTTP API, on an OS-chosen port of 127.0.0.1. Every request needs
 * `Authorization: Bearer <token>`. Two endpoints (see specs/intellij/plugin.md):
 *
 * - `GET /ide`: the IDE, its open projects, loaded plugins, and the classpath to compile against.
 * - `POST /execute?class=<fqn>[&project=<id>]`: the body is a JAR. Runs the [RedvigScript] named
 *   by `class` and streams events as NDJSON. A `heartbeat` event every [heartbeat] lets the plugin
 *   notice a caller that went away, and cancel the script.
 */
internal class HttpApi(
    private val backend: ApiBackend,
    private val token: String,
    private val scope: CoroutineScope,
    private val jarDirectory: Path,
    private val heartbeat: Duration = 10.seconds,
) : AutoCloseable {
    private val log = logger<HttpApi>()
    private val executor: ExecutorService = Executors.newCachedThreadPool { runnable ->
        Thread(runnable, "redvig-api").apply { isDaemon = true }
    }
    private val server: HttpServer = HttpServer.create(InetSocketAddress(LOOPBACK, 0), 0).apply {
        createContext("/") { exchange -> exchange.use { handle(it) } }
        executor = this@HttpApi.executor
        start()
    }

    val url: String = "http://${LOOPBACK.hostAddress}:${server.address.port}/"

    override fun close() {
        server.stop(0)
        executor.shutdownNow()
    }

    private fun handle(exchange: HttpExchange) {
        try {
            if (!isAuthorized(exchange)) return exchange.respondText(401, "Missing or wrong bearer token")
            val method = exchange.requestMethod
            when (exchange.requestURI.path) {
                "/ide" -> when (method) {
                    "GET" -> exchange.respondText(200, toJson(backend.describe()), JSON)
                    else -> exchange.respondText(405, "Use GET")
                }
                "/execute" -> when (method) {
                    "POST" -> execute(exchange)
                    else -> exchange.respondText(405, "Use POST")
                }
                else -> exchange.respondText(404, "Unknown endpoint. Use GET /ide or POST /execute")
            }
        } catch (e: Throwable) {
            if (e is CancellationException) throw e
            log.warn("redvig API request failed: ${exchange.requestMethod} ${exchange.requestURI}", e)
            // Fails silently if the response has started; /execute reports its own errors as events.
            runCatching { exchange.respondText(500, e.toString()) }
        }
    }

    private fun execute(exchange: HttpExchange) {
        val query = parseQuery(exchange.requestURI.rawQuery)
        val className = query["class"]
            ?: return exchange.respondText(400, "Missing query parameter: class")
        val projectId = query["project"]
        val project = projectId?.let {
            backend.findProject(it) ?: return exchange.respondText(404, "No open project with id: $it")
        }

        val jar = Files.createTempFile(jarDirectory, "script-", ".jar")
        exchange.requestBody.use { Files.copy(it, jar, REPLACE_EXISTING) }

        exchange.responseHeaders.set("Content-Type", NDJSON)
        exchange.sendResponseHeaders(200, 0) // 0: chunked, the stream ends when the script does

        lateinit var job: Job
        val events = EventStream(exchange.responseBody) { job.cancel(CancellationException("The caller disconnected")) }
        val context = object : RedvigContext {
            override val project: Project? = project
            override fun println(value: Any?) = events.send(mapOf("type" to "output", "text" to value.toString()))
        }
        job = scope.launch(Dispatchers.Default) {
            try {
                runScript(jar, className, backend.scriptParentClassLoader(), context)
                events.finish(mapOf("type" to "done"))
            } catch (e: CancellationException) {
                events.finish(mapOf("type" to "error", "message" to "Cancelled: ${e.message}"))
                throw e
            } catch (e: Throwable) {
                events.finish(mapOf("type" to "error", "message" to e.toString(), "stacktrace" to e.stackTraceToString()))
            }
        }
        val heartbeats = scope.launch {
            while (true) {
                delay(heartbeat)
                events.send(mapOf("type" to "heartbeat"))
            }
        }
        try {
            runBlocking { job.join() }
        } finally {
            heartbeats.cancel()
        }
    }

    private fun isAuthorized(exchange: HttpExchange): Boolean {
        val header = exchange.requestHeaders.getFirst("Authorization") ?: return false
        return MessageDigest.isEqual(header.toByteArray(), "Bearer $token".toByteArray())
    }

    private companion object {
        val LOOPBACK: InetAddress = InetAddress.getByName("127.0.0.1")
        const val JSON = "application/json; charset=utf-8"
        const val NDJSON = "application/x-ndjson; charset=utf-8"
    }
}

/**
 * Loads [className] from [jar] in a new class loader under [parent] and runs it. The loader is not
 * closed afterwards: the script may have registered listeners or started work whose classes load later.
 */
internal suspend fun runScript(jar: Path, className: String, parent: ClassLoader, context: RedvigContext) {
    val loader = URLClassLoader("redvig-script", arrayOf(jar.toUri().toURL()), parent)
    val scriptClass = loader.loadClass(className)
    require(RedvigScript::class.java.isAssignableFrom(scriptClass)) {
        "$className does not implement ${RedvigScript::class.java.name}"
    }
    val script = try {
        scriptClass.getConstructor().newInstance() as RedvigScript
    } catch (e: InvocationTargetException) {
        throw e.targetException
    }
    script.run(context)
}

/**
 * One JSON object per line. [finish] sends the last event; later sends are dropped. If the caller
 * disconnects, sends are dropped too and [onDisconnect] runs once.
 */
private class EventStream(private val out: OutputStream, private val onDisconnect: () -> Unit) {
    private var closed = false

    @Synchronized
    fun send(event: Map<String, Any?>) {
        if (closed) return
        try {
            out.write((toJson(event) + "\n").toByteArray(Charsets.UTF_8))
            out.flush()
        } catch (_: IOException) {
            closed = true
            onDisconnect()
        }
    }

    @Synchronized
    fun finish(event: Map<String, Any?>) {
        send(event)
        closed = true
    }
}

private fun HttpExchange.respondText(status: Int, text: String, contentType: String = "text/plain; charset=utf-8") {
    val bytes = text.toByteArray(Charsets.UTF_8)
    responseHeaders.set("Content-Type", contentType)
    sendResponseHeaders(status, if (bytes.isEmpty()) -1 else bytes.size.toLong())
    if (bytes.isNotEmpty()) responseBody.use { it.write(bytes) }
}

private fun parseQuery(rawQuery: String?): Map<String, String> =
    rawQuery.orEmpty().split('&').filter { it.isNotEmpty() }.associate { pair ->
        val key = pair.substringBefore('=')
        val value = pair.substringAfter('=', "")
        URLDecoder.decode(key, Charsets.UTF_8) to URLDecoder.decode(value, Charsets.UTF_8)
    }
