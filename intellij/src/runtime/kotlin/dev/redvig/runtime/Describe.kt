package dev.redvig.runtime

import com.intellij.ide.plugins.PluginManagerCore
import com.intellij.openapi.project.ProjectManager
import dev.redvig.intellij.IdeClassLoaders
import dev.redvig.intellij.api.RedvigContext
import dev.redvig.intellij.api.RedvigEntry

/**
 * Tells what is open and what to compile against, as events: `project` (id, name, and path, one per
 * line), `plugin` (id and version), and, when the `classpath` argument is set, `classpath` (one entry).
 */
class Describe : RedvigEntry {
    override suspend fun run(context: RedvigContext) {
        for (project in ProjectManager.getInstance().openProjects.filter { !it.isDisposed }) {
            context.send("project", listOf(project.locationHash, project.name, project.basePath.orEmpty()).joinToString("\n"))
        }
        for (plugin in PluginManagerCore.loadedPlugins) {
            context.send("plugin", "${plugin.pluginId.idString}\n${plugin.version}")
        }
        if ("classpath" in context.arguments) {
            IdeClassLoaders.classpath().forEach { context.send("classpath", it.toString()) }
        }
    }
}
