package dev.redvig.intellij

import com.intellij.ide.plugins.PluginManagerCore
import com.intellij.ide.plugins.contentModules
import com.intellij.util.lang.UrlClassLoader
import java.net.URL
import java.nio.file.Files
import java.nio.file.Path
import java.util.Collections
import java.util.Enumeration
import java.util.concurrent.ConcurrentHashMap

/**
 * The class loaders of every loaded plugin, the platform's first. Since 2025.3 a plugin is split into
 * content modules, each with its own loader, so those are included too: without them, code that
 * compiles against a content-module class (for example Java PSI search) cannot load it.
 *
 * Public for the code of redvig that runs in the IDE: it reports [classpath] to compile against.
 */
object IdeClassLoaders {
    fun loaders(): List<ClassLoader> =
        PluginManagerCore.loadedPlugins.asSequence()
            .flatMap { plugin ->
                // `contentModules` is internal platform API; devrig has used it since 2025.3.
                val modules = runCatching { plugin.contentModules.map { it.pluginClassLoader } }.getOrDefault(emptyList())
                sequenceOf(plugin.pluginClassLoader) + modules
            }
            .filterNotNull()
            .distinct()
            .toList()

    /** The JARs and directories to put on the kotlinc classpath when compiling a script for this IDE. */
    fun classpath(): List<Path> =
        loaders().filterIsInstance<UrlClassLoader>()
            .flatMap { it.files }
            .distinct()
            .filter { Files.exists(it) }

    /**
     * A parent for script class loaders that resolves a class through every plugin. It caches which
     * loader answered for each package, so later lookups in that package skip the walk.
     */
    fun scriptParent(): ClassLoader = AllPluginsClassLoader(loaders())
}

private class AllPluginsClassLoader(private val loaders: List<ClassLoader>) : ClassLoader("redvig-all-plugins", null) {
    private val byPackage = ConcurrentHashMap<String, ClassLoader>()

    override fun findClass(name: String): Class<*> {
        val packageName = name.substringBeforeLast('.', "")
        byPackage[packageName]?.let { known ->
            try {
                return known.loadClass(name)
            } catch (_: ClassNotFoundException) {
                // A split package: walk all loaders below.
            }
        }
        for (loader in loaders) {
            try {
                return loader.loadClass(name).also { byPackage[packageName] = loader }
            } catch (_: ClassNotFoundException) {
                // Try the next plugin.
            }
        }
        throw ClassNotFoundException(name)
    }

    override fun findResource(name: String): URL? = loaders.firstNotNullOfOrNull { it.getResource(name) }

    override fun findResources(name: String): Enumeration<URL> =
        Collections.enumeration(loaders.flatMap { Collections.list(it.getResources(name)) }.distinct())
}
