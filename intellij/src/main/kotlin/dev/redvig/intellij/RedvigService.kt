package dev.redvig.intellij

import com.intellij.ide.AppLifecycleListener
import com.intellij.ide.plugins.PluginManagerCore
import com.intellij.openapi.Disposable
import com.intellij.openapi.application.ApplicationInfo
import com.intellij.openapi.application.ApplicationManager
import com.intellij.openapi.application.ApplicationNamesInfo
import com.intellij.openapi.application.PathManager
import com.intellij.openapi.components.Service
import com.intellij.openapi.components.service
import com.intellij.openapi.diagnostic.thisLogger
import com.intellij.openapi.extensions.PluginId
import com.intellij.openapi.project.Project
import com.intellij.openapi.util.ShutDownTracker
import com.intellij.openapi.startup.ProjectActivity
import java.nio.file.Files
import java.nio.file.Path
import java.time.Instant
import kotlin.io.path.ExperimentalPathApi
import kotlin.io.path.deleteRecursively
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

const val PLUGIN_ID = "dev.redvig"

/**
 * Opens the [ScriptSocket] and owns the port file ([MarkerFile]) of this IDE process. Starts once,
 * from whichever comes first: the IDE frame or a project opening. Disposing it (IDE exit or plugin
 * unload) closes the socket and deletes both files.
 */
@Service(Service.Level.APP)
class RedvigService(private val scope: CoroutineScope) : Disposable {
    private val log = thisLogger()
    private var socket: ScriptSocket? = null
    private var marker: MarkerFile? = null
    private var jarDirectory: Path? = null
    private var disposed = false
    private val atShutdown = Runnable(::close)

    @Synchronized
    fun start() {
        if (socket != null || disposed) return
        try {
            val pid = ProcessHandle.current().pid()
            val jars = Files.createTempDirectory("redvig-scripts-").also { jarDirectory = it }
            val directory = privateDirectory(redvigHome().resolve("ide"))
            val marker = MarkerFile(directory, pid).also { marker = it }
            // A socket path has room for about 100 bytes, and a home directory can be long.
            val path = directory.resolve("$pid.sock").takeIf { it.toString().toByteArray().size <= 100 }
                ?: jars.resolve("s")
            val requests = RequestReader(RequestReader.builtInKeys(), pid)
            val socket = ScriptSocket(path, requests, scope, jars, IdeClassLoaders::scriptParent).also { socket = it }
            marker.write(
                toJson(
                    mapOf(
                        "schema" to 1,
                        "pid" to pid,
                        "socket" to socket.path.toString(),
                        "createdAt" to Instant.now().toString(),
                        "ide" to ideInfo(),
                        "plugin" to pluginInfo(),
                    )
                )
            )
            // When the process is told to end (SIGTERM, logging out), the IDE does not dispose its services.
            ShutDownTracker.getInstance().registerShutdownTask(atShutdown)
            log.info("redvig listens on ${socket.path}; port file ${marker.file}")
        } catch (e: Exception) {
            log.warn("Failed to start redvig", e)
        }
    }

    override fun dispose() {
        ShutDownTracker.getInstance().unregisterShutdownTask(atShutdown)
        close()
    }

    @OptIn(ExperimentalPathApi::class)
    @Synchronized
    private fun close() {
        disposed = true
        runCatching { marker?.delete() }.onFailure { log.warn("Failed to delete the redvig port file", it) }
        runCatching { socket?.close() }
        runCatching { jarDirectory?.deleteRecursively() }
    }
}

/** Starts redvig when the IDE frame appears, before any project opens. */
class RedvigAppListener : AppLifecycleListener {
    override fun appFrameCreated(commandLineArgs: MutableList<String>) {
        ApplicationManager.getApplication().executeOnPooledThread { service<RedvigService>().start() }
    }
}

/** Starts redvig when a project opens, for IDEs that start without a frame (for example headless). */
class RedvigProjectActivity : ProjectActivity {
    override suspend fun execute(project: Project) {
        withContext(Dispatchers.IO) { service<RedvigService>().start() }
    }
}

private fun ideInfo(): Map<String, Any?> {
    val info = ApplicationInfo.getInstance()
    return mapOf(
        "name" to ApplicationNamesInfo.getInstance().fullProductName,
        "version" to info.fullVersion,
        "build" to info.build.asString(),
        "home" to PathManager.getHomePath(),
        "javaHome" to System.getProperty("java.home"),
    )
}

private fun pluginInfo(): Map<String, Any?> =
    mapOf("id" to PLUGIN_ID, "version" to PluginManagerCore.getPlugin(PluginId.getId(PLUGIN_ID))?.version)

/** `~/.redvig`, as in specs/distribution/home-layout.md. */
private fun redvigHome(): Path = Path.of(System.getProperty("user.home"), ".redvig")
