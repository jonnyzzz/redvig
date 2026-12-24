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
import com.intellij.openapi.project.ProjectManager
import com.intellij.openapi.startup.ProjectActivity
import java.nio.file.Files
import java.nio.file.Path
import java.security.SecureRandom
import java.time.Instant
import kotlin.io.path.ExperimentalPathApi
import kotlin.io.path.deleteRecursively
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

const val PLUGIN_ID = "dev.redvig"

/**
 * Runs the API ([HttpApi]) and owns the port file ([MarkerFile]) for this IDE process. Starts once,
 * from whichever comes first: the IDE frame or a project opening. Disposing it (IDE exit or plugin
 * unload) stops the API and deletes the port file.
 */
@Service(Service.Level.APP)
class RedvigService(private val scope: CoroutineScope) : Disposable {
    private val log = thisLogger()
    private var api: HttpApi? = null
    private var marker: MarkerFile? = null
    private var jarDirectory: Path? = null
    private var disposed = false

    @Synchronized
    fun start() {
        if (api != null || disposed) return
        try {
            val token = newToken()
            val jars = Files.createTempDirectory("redvig-scripts-").also { jarDirectory = it }
            val api = HttpApi(IntelliJBackend, token, scope, jars).also { api = it }
            val pid = ProcessHandle.current().pid()
            val marker = MarkerFile(redvigHome().resolve("ide"), pid).also { marker = it }
            marker.write(
                toJson(
                    mapOf(
                        "schema" to 1,
                        "pid" to pid,
                        "url" to api.url,
                        "token" to token,
                        "createdAt" to Instant.now().toString(),
                        "ide" to ideInfo(),
                        "plugin" to pluginInfo(),
                    )
                )
            )
            log.info("redvig API is at ${api.url}; port file ${marker.file}")
        } catch (e: Exception) {
            log.warn("Failed to start the redvig API", e)
        }
    }

    @OptIn(ExperimentalPathApi::class)
    @Synchronized
    override fun dispose() {
        disposed = true
        runCatching { marker?.delete() }.onFailure { log.warn("Failed to delete the redvig port file", it) }
        runCatching { api?.close() }
        runCatching { jarDirectory?.deleteRecursively() }
    }

    private fun newToken(): String {
        val bytes = ByteArray(32).also { SecureRandom().nextBytes(it) }
        return bytes.joinToString("") { "%02x".format(it) }
    }
}

/** Starts the API when the IDE frame appears, before any project opens. */
class RedvigAppListener : AppLifecycleListener {
    override fun appFrameCreated(commandLineArgs: MutableList<String>) {
        ApplicationManager.getApplication().executeOnPooledThread { service<RedvigService>().start() }
    }
}

/** Starts the API when a project opens, for IDEs that start without a frame (for example headless). */
class RedvigProjectActivity : ProjectActivity {
    override suspend fun execute(project: Project) {
        withContext(Dispatchers.IO) { service<RedvigService>().start() }
    }
}

private object IntelliJBackend : ApiBackend {
    override fun describe(): Map<String, Any?> = mapOf(
        "pid" to ProcessHandle.current().pid(),
        "ide" to ideInfo(),
        "plugin" to pluginInfo(),
        "projects" to openProjects().map { project ->
            mapOf("id" to project.locationHash, "name" to project.name, "path" to project.basePath)
        },
        "plugins" to PluginManagerCore.loadedPlugins.map { plugin ->
            mapOf("id" to plugin.pluginId.idString, "name" to plugin.name, "version" to plugin.version)
        },
        "classpath" to IdeClassLoaders.classpath().map { it.toString() },
    )

    override fun findProject(id: String): Project? = openProjects().firstOrNull { it.locationHash == id }

    override fun scriptParentClassLoader(): ClassLoader = IdeClassLoaders.scriptParent()

    private fun openProjects(): List<Project> = ProjectManager.getInstance().openProjects.filter { !it.isDisposed }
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
