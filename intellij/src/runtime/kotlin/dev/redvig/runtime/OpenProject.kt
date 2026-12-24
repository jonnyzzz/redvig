/* Copyright 2025-2026 Eugene Petrenko (mcp@jonnyzzz.com); Copyright 2025-2026 JetBrains. Use of this source code is governed by the Apache 2.0 license. */
// Adapted for redvig from MCP Steroid v0.102 (OpenProjectToolHandler.kt).
package dev.redvig.runtime

import com.intellij.ide.impl.OpenProjectTask
import com.intellij.ide.impl.ProjectUtil
import com.intellij.openapi.project.Project
import com.intellij.openapi.project.ProjectManager
import com.intellij.openapi.project.ex.ProjectManagerEx
import com.intellij.openapi.vfs.LocalFileSystem
import com.intellij.platform.PlatformProjectOpenProcessor
import com.intellij.projectImport.ProjectOpenProcessor
import dev.redvig.intellij.api.RedvigContext
import java.awt.Dialog
import java.nio.file.Path
import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Opens the directory `path` in a new window and returns when the project is open, or when a dialog waits
 * for the user. Whether to trust the project is such a question: redvig neither answers nor avoids it.
 */
class OpenProject : Action() {
    override suspend fun act(context: RedvigContext) {
        val path = Path.of(context.arguments.getValue("path")).toRealPath()
        fun print(state: String, project: Project) = context.send("output", "$state project ${project.name}  ${project.basePath}")
        ProjectManager.getInstance().openProjects.firstOrNull { !it.isDisposed && realPath(it) == path }?.let {
            return print("already open:", it)
        }

        // Not a child of this request, which ends when a dialog asks something.
        val opening = CoroutineScope(SupervisorJob() + Dispatchers.Default).async {
            open(path)
        }
        try {
            var seen: String? = null
            while (withTimeoutOrNull(1000.milliseconds) { opening.join() } == null) {
                val dialog = onEventThread { modalDialog()?.let { it.describe() + content(it.window as Dialog) } }
                // Twice, because the IDE may show one for a moment only.
                if (dialog != null && dialog == seen) throw Failure(waiting(dialog))
                seen = dialog
            }
        } catch (e: CancellationException) {
            opening.cancel()
            throw e
        }
        print("opened:", opening.await() ?: throw Failure("the IDE did not open $path: it was cancelled, or not trusted"))
    }

    /** As File | Open does: also a directory that no IDE opened before, and with the import of its build. */
    private suspend fun open(path: Path): Project? {
        val directory = LocalFileSystem.getInstance().refreshAndFindFileByNioFile(path)
        val build = ProjectOpenProcessor.EXTENSION_POINT_NAME.extensionList.any {
            it !is PlatformProjectOpenProcessor && directory != null && it.canOpenProject(directory)
        }
        if (build) return ProjectUtil.openOrImportAsync(path, OpenProjectTask.build().withForceOpenInNewFrame(true))
        // The same without the build. In 2026.1 the function above forgets the new window here, and asks the user.
        val options = PlatformProjectOpenProcessor.createOptionsToOpenDotIdeaOrCreateNewIfNotExists(path, null)
        return ProjectManagerEx.getInstanceEx().openProjectAsync(path, options.withForceOpenInNewFrame(true))
    }

    private fun realPath(project: Project): Path? = project.basePath?.let { runCatching { Path.of(it).toRealPath() }.getOrNull() }

    private fun waiting(dialog: String) = "not open yet, the IDE waits for the user in a dialog:\n$dialog\n" +
        "Ask the user to answer it in the IDE. The project then opens, and `ide windows` lists it."
}
