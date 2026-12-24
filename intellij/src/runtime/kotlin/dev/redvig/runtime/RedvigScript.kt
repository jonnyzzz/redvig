/* Copyright 2025-2026 Eugene Petrenko (mcp@jonnyzzz.com); Copyright 2025-2026 JetBrains. Use of this source code is governed by the Apache 2.0 license. */
/* Adapted from mcp-steroid's McpScriptContext.kt (Apache-2.0), and modified for redvig. */
package dev.redvig.runtime

import com.intellij.codeInsight.daemon.impl.HighlightInfo
import com.intellij.openapi.Disposable
import com.intellij.openapi.application.edtWriteAction
import com.intellij.openapi.project.DumbService
import com.intellij.openapi.project.Project
import com.intellij.openapi.project.ProjectManager
import com.intellij.openapi.util.Disposer
import com.intellij.openapi.vfs.VirtualFile
import com.intellij.platform.backend.observation.Observation
import com.intellij.psi.PsiFile
import com.intellij.psi.search.GlobalSearchScope
import dev.redvig.intellij.api.RedvigContext
import dev.redvig.intellij.api.RedvigEntry
import java.io.IOException
import java.util.concurrent.atomic.AtomicLong
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds
import com.intellij.openapi.application.readAction as platformReadAction
import com.intellij.openapi.application.smartReadAction as platformSmartReadAction

/** The base of the class that redvig wraps the agent's code into; the code is the body of [script]. */
abstract class RedvigScript : RedvigEntry {
    abstract suspend fun ScriptContext.script()

    final override suspend fun run(context: RedvigContext) = guarded(context) {
        val disposable = Disposer.newDisposable("redvig script")
        try {
            ScriptContext(context, disposable).script()
        } finally {
            Disposer.dispose(disposable)
            // The caller reads the files as soon as the run is over.
            try {
                finishWrites()
            } catch (e: IOException) {
                context.send("warning", "The IDE could not write a file: $e")
            }
        }
    }
}

/** What the agent's code has in scope (specs/intellij/script-api.md). */
class ScriptContext internal constructor(private val context: RedvigContext, val disposable: Disposable) {
    /** The project that redvig chose for this run. */
    val project: Project by lazy {
        val id = context.arguments["project"] ?: error("No project is open in this IDE")
        ProjectManager.getInstance().openProjects.firstOrNull { it.locationHash == id && !it.isDisposed }
            ?: error("The project was closed")
    }

    // Output. Safe to call from any thread.

    /** Prints the values, separated by spaces, and ends the line. */
    fun println(vararg values: Any?) = context.send("output", values.joinToString(" "))

    /**
     * Prints indented JSON. Maps, collections, arrays, data classes, records, and the classes of the script
     * become JSON; any other object is its `toString()`. A string is printed as it is, so that JSON text stays JSON.
     */
    fun printJson(obj: Any?) = println(obj as? String ?: formatJson(obj))

    /**
     * Prints CSV with a header line. The values of [dictColumns] are listed once, before the header, and
     * the rows have short ids for them: this saves tokens when long paths repeat.
     */
    fun printCsv(headers: List<String>, rows: Iterable<List<Any?>>, dictColumns: Set<String> = emptySet()) =
        println(formatCsv(headers, rows, dictColumns))

    /** Prints TOON (https://toonformat.dev), which is shorter than JSON for lists of records with the same keys. */
    fun printToon(value: Any?) = println(formatToon(value))

    /** Prints an exception with its stack trace. The run goes on, and does not fail because of it. */
    fun printException(message: String, throwable: Throwable) = println("ERROR: $message\n${throwable.stackTraceToString()}")

    private val lastProgress = AtomicLong(System.nanoTime() - SECOND)

    /** Tells the user what the code does now. It is not part of the output; at most one message a second is sent. */
    fun progress(message: String) {
        val (last, now) = lastProgress.get() to System.nanoTime()
        if (now - last >= SECOND && lastProgress.compareAndSet(last, now)) context.send("progress", message)
    }

    /** Something that the caller must see, but that is not output: it could be JSON. */
    internal fun warning(message: String) = context.send("warning", message)

    // Waiting.

    /** Waits until indexing is over. It may start again right after that, so prefer [smartReadAction]. */
    suspend fun waitForSmartMode() {
        if (!DumbService.isDumb(project)) return
        progress("Waiting for indexing")
        smartReadAction { }
    }

    /**
     * Waits until the IDE has configured the project: the import of a build, downloads, and indexing.
     * It only waits. Returns whether there was anything to wait for.
     */
    suspend fun awaitConfiguration(): Boolean = Observation.awaitConfiguration(project, ::progress)

    /** Commits and saves all documents, and reads changes on the disk: the IDE and the disk are the same after it. */
    suspend fun syncDocuments() = saveAndRefresh()

    // Read and write actions.

    /** Reads PSI, files, and the project model. The action starts over when a write action interrupts it. */
    suspend fun <T> readAction(action: () -> T): T = platformReadAction(action)

    /** [readAction] that runs when the indexes are ready. */
    suspend fun <T> smartReadAction(action: () -> T): T = platformSmartReadAction(project, action)

    /** Changes documents, PSI, and files, on the UI thread. */
    suspend fun <T> writeAction(action: () -> T): T = edtWriteAction(action)

    // Files.

    /** The files of the project, without libraries. */
    fun projectScope(): GlobalSearchScope = GlobalSearchScope.projectScope(project)

    /** The files of the project and of its libraries. */
    fun allScope(): GlobalSearchScope = GlobalSearchScope.allScope(project)

    /**
     * The file, or null if there is none. Reads its current state from the disk first, unless the IDE has
     * unsaved changes of it. Inside a read or write action that is impossible, so call this outside of them:
     * there it can be out of date, and throws for a file that the IDE does not know yet.
     */
    fun findFile(absolutePath: String): VirtualFile? = findLocalFile(absolutePath)

    /** [findFile] for a path in the project directory. Takes absolute paths too. */
    fun findProjectFile(relativePath: String): VirtualFile? = projectPath(relativePath)?.let(::findFile)

    /**
     * The files whose path in the project directory matches a glob, sorted. As in `java.nio`,
     * `*.md` is in the root only, and a double star before a slash needs at least one directory. Does not refresh from the disk.
     */
    suspend fun findProjectFiles(globPattern: String): List<VirtualFile> = globProjectFiles(globPattern)

    /** The PSI of [findFile]. */
    suspend fun findPsiFile(absolutePath: String): PsiFile? = findFile(absolutePath)?.let { psiOf(it) }

    /** The PSI of [findProjectFile]. */
    suspend fun findProjectPsiFile(relativePath: String): PsiFile? = findProjectFile(relativePath)?.let { psiOf(it) }

    // Inspections.

    /**
     * Runs the enabled inspections of the project on a file. It needs no editor and no focus, so prefer it to
     * the highlighting below. An inspection that crashes does not stop the others; see [InspectionRunResult.failedTools].
     */
    suspend fun runInspectionsDirectly(file: VirtualFile, includeInfoSeverity: Boolean = false): InspectionRunResult =
        inspect(file, includeInfoSeverity)

    /** Whether the highlighting of the file in the selected editor is complete. */
    suspend fun isEditorHighlightingCompleted(file: VirtualFile): Boolean = highlightingCompleted(file)

    /** Waits for the highlighting of a file that is open in an editor. Returns false after [timeout]. */
    suspend fun waitForEditorHighlighting(file: VirtualFile, timeout: Duration = 30.seconds): Boolean =
        awaitHighlighting(file, timeout)

    /**
     * What the open editor of the file highlights, from [minSeverityValue] on (200 is a weak warning).
     * Empty after [timeout]. The IDE may not highlight while its window has no focus.
     */
    suspend fun getHighlightsWhenReady(
        file: VirtualFile,
        minSeverityValue: Int = 200,
        timeout: Duration = 30.seconds,
    ): List<HighlightInfo> = if (waitForEditorHighlighting(file, timeout)) highlights(file, minSeverityValue) else emptyList()

    // Patches.

    /**
     * Applies a unified diff: all of it, or nothing and an exception that names the hunks that do not fit.
     * Hunks may have moved, and one that the file already has is fine. Changes, creates, and deletes files
     * of the project as one command that can be undone. With [dryRun] it only checks.
     */
    suspend fun applyPatch(patch: String, dryRun: Boolean = false): List<PatchedFile> = applyUnifiedDiff(patch, dryRun)
}

private const val SECOND = 1_000_000_000L
