/* Copyright 2025-2026 Eugene Petrenko (mcp@jonnyzzz.com); Copyright 2025-2026 JetBrains. Use of this source code is governed by the Apache 2.0 license. */
/* Adapted from mcp-steroid's McpScriptContextImpl.kt (Apache-2.0), and modified for redvig. */
package dev.redvig.runtime

import com.intellij.openapi.application.ApplicationManager
import com.intellij.openapi.application.EDT
import com.intellij.openapi.fileEditor.FileDocumentManager
import com.intellij.openapi.progress.ProgressManager
import com.intellij.openapi.vfs.LocalFileSystem
import com.intellij.openapi.vfs.VfsUtil
import com.intellij.openapi.vfs.VfsUtilCore
import com.intellij.openapi.vfs.VirtualFile
import com.intellij.openapi.vfs.newvfs.RefreshQueue
import com.intellij.psi.PsiDocumentManager
import com.intellij.psi.PsiFile
import com.intellij.psi.PsiManager
import java.io.IOException
import java.lang.reflect.InvocationTargetException
import java.nio.file.FileSystems
import java.nio.file.Files
import java.nio.file.Path
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

internal fun findLocalFile(path: String): VirtualFile? {
    val files = LocalFileSystem.getInstance()
    // A refresh under a read lock waits for a write action that can never start.
    if (ApplicationManager.getApplication().isReadAccessAllowed) {
        val known = files.findFileByPath(path)?.takeIf { it.isValid }
        check(known != null || !Files.exists(Path.of(path))) { "The IDE does not know $path yet: find it outside of the read or write action" }
        return known
    }
    val file = files.refreshAndFindFileByPath(path) ?: return null
    // That call does not look again at a file that the IDE knows. A refresh of a file with unsaved changes
    // would open a dialog about the conflict, and the unsaved text is the newest one.
    if (!FileDocumentManager.getInstance().isFileModified(file)) VfsUtil.markDirtyAndRefresh(false, false, false, file)
    return file.takeIf { it.isValid }
}

internal fun ScriptContext.projectPath(path: String): String? =
    if (path.startsWith("/") || Path.of(path).isAbsolute) path else project.basePath?.let { "$it/$path" }

internal suspend fun ScriptContext.globProjectFiles(glob: String): List<VirtualFile> {
    val matcher = FileSystems.getDefault().getPathMatcher("glob:$glob")
    val root = findProjectFile("") ?: return emptyList()
    return readAction {
        val found = ArrayList<VirtualFile>()
        VfsUtilCore.iterateChildrenRecursively(root, null) { file ->
            ProgressManager.checkCanceled()
            if (!file.isDirectory && matcher.matches(Path.of(VfsUtilCore.getRelativePath(file, root)!!))) found += file
            true
        }
        found.sortedBy { it.path }
    }
}

internal suspend fun ScriptContext.psiOf(file: VirtualFile): PsiFile? =
    readAction { if (file.isValid) PsiManager.getInstance(project).findFile(file) else null }

internal suspend fun ScriptContext.saveAndRefresh() {
    withContext(Dispatchers.EDT) {
        PsiDocumentManager.getInstance(project).commitAllDocuments()
        FileDocumentManager.getInstance().saveAllDocuments()
    }
    finishWrites()
    // Not on the UI thread: it would scan the whole project there.
    val root = project.basePath?.let { LocalFileSystem.getInstance().findFileByPath(it) } ?: return
    withContext(Dispatchers.Default) { RefreshQueue.getInstance().refresh(true, listOf(root)) }
}

/**
 * Waits until the files that the IDE has saved are on the disk. Newer IDEs write them in the background, and
 * until then others see the old or an empty file. The method that waits is internal, and 2026.1 does not have it.
 */
internal fun finishWrites() {
    val files = LocalFileSystem.getInstance()
    val fsync = files.javaClass.methods.firstOrNull { it.name == "fsync" && it.parameterCount == 0 } ?: return
    try {
        fsync.invoke(files)
    } catch (e: InvocationTargetException) {
        throw e.targetException as? IOException ?: e
    }
}
