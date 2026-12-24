package dev.redvig.intellij

import com.intellij.openapi.diagnostic.logger
import dev.redvig.intellij.api.RedvigContext
import dev.redvig.intellij.api.RedvigEntry
import java.io.BufferedInputStream
import java.io.IOException
import java.io.OutputStream
import java.lang.reflect.InvocationTargetException
import java.net.StandardProtocolFamily
import java.net.URLClassLoader
import java.net.UnixDomainSocketAddress
import java.nio.channels.Channels
import java.nio.channels.ClosedChannelException
import java.nio.channels.ServerSocketChannel
import java.nio.channels.SocketChannel
import java.nio.file.Files
import java.nio.file.Path
import java.util.concurrent.Executors
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds

/**
 * Runs signed JARs that arrive on a Unix domain socket, one request per connection, and streams their
 * events back as JSON lines. Everything redvig does in the IDE is such a JAR (specs/intellij/plugin.md).
 *
 * [parent] gives the class loader above the JARs: the platform and every plugin.
 */
internal class ScriptSocket(
    val path: Path,
    private val requests: RequestReader,
    private val scope: CoroutineScope,
    private val jarDirectory: Path,
    private val parent: () -> ClassLoader,
    private val heartbeat: Duration = 10.seconds,
) : AutoCloseable {
    private val log = logger<ScriptSocket>()
    private val threads = Executors.newCachedThreadPool { runnable ->
        Thread(runnable, "redvig").apply { isDaemon = true }
    }
    private val server: ServerSocketChannel

    init {
        Files.deleteIfExists(path) // From a crashed process that had this pid.
        server = ServerSocketChannel.open(StandardProtocolFamily.UNIX).bind(UnixDomainSocketAddress.of(path))
        // The directory is private too (see [privateDirectory]), so there is no moment when others can connect.
        ownerOnly(path, directory = false)
        threads.execute(::accept)
    }

    override fun close() {
        server.close()
        threads.shutdownNow()
        Files.deleteIfExists(path)
    }

    private fun accept() {
        while (true) {
            val client = try {
                server.accept()
            } catch (_: ClosedChannelException) {
                return
            } catch (e: IOException) {
                log.warn("The redvig socket failed", e)
                return
            }
            threads.execute { client.use(::serve) }
        }
    }

    private fun serve(client: SocketChannel) {
        lateinit var job: Job
        val events = EventStream(Channels.newOutputStream(client)) {
            job.cancel(CancellationException("The caller disconnected"))
        }
        job = scope.launch(Dispatchers.IO, CoroutineStart.LAZY) {
            try {
                val input = BufferedInputStream(Channels.newInputStream(client), 1 shl 16)
                val request = requests.read(input)
                run(request, request.readJars(input, jarDirectory), events)
                events.finish("done", "")
            } catch (e: CancellationException) {
                events.finish("error", "Cancelled: ${e.message}")
                throw e
            } catch (e: Rejected) {
                log.warn("Rejected a redvig request: ${e.message}")
                events.finish("rejected", e.message!!)
                // The caller may still be sending. Closing now would give it a broken pipe instead of the answer.
                runCatching {
                    client.shutdownOutput()
                    Channels.newInputStream(client).transferTo(OutputStream.nullOutputStream())
                }
            } catch (e: IOException) {
                events.finish("error", e.toString())
            } catch (e: Throwable) {
                events.finish("error", e.stackTraceToString())
            }
        }
        val heartbeats = scope.launch {
            while (true) {
                delay(heartbeat)
                events.send("heartbeat", "")
            }
        }
        try {
            runBlocking { job.join() }
        } finally {
            heartbeats.cancel()
        }
    }

    /** The loader is not closed: listeners that the code registered may load classes later. */
    private suspend fun run(request: Request, jars: List<Path>, events: EventStream) {
        val loader = URLClassLoader("redvig-script", jars.map { it.toUri().toURL() }.toTypedArray(), parent())
        val entry = try {
            loader.loadClass(request.className).getConstructor().newInstance() as RedvigEntry
        } catch (e: InvocationTargetException) {
            throw e.targetException
        }
        withContext(Dispatchers.Default) {
            entry.run(object : RedvigContext {
                override val arguments = request.arguments
                override fun send(type: String, text: String) = events.send(type, text)
            })
        }
    }
}

/**
 * One JSON object per line. [finish] sends the last event; later ones are dropped. If the caller
 * disconnects, events are dropped too and [onDisconnect] runs once.
 */
private class EventStream(private val out: OutputStream, private val onDisconnect: () -> Unit) {
    private var closed = false

    @Synchronized
    fun send(type: String, text: String) {
        if (closed) return
        try {
            out.write((toJson(mapOf("type" to type, "text" to text)) + "\n").toByteArray())
            out.flush()
        } catch (_: IOException) {
            closed = true
            onDisconnect()
        }
    }

    @Synchronized
    fun finish(type: String, text: String) {
        send(type, text)
        closed = true
    }
}
