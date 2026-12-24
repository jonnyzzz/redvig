/* Copyright 2025-2026 Eugene Petrenko (mcp@jonnyzzz.com); Copyright 2025-2026 JetBrains. Use of this source code is governed by the Apache 2.0 license. */
/* Adapted from mcp-steroid's McpScriptContextImpl.kt and InspectionCrashIsolation.kt (Apache-2.0), and modified for redvig. */
package dev.redvig.runtime

import com.intellij.codeInsight.daemon.HighlightDisplayKey
import com.intellij.codeInspection.InspectionEngine
import com.intellij.codeInspection.LocalInspectionTool
import com.intellij.codeInspection.LocalInspectionToolSession
import com.intellij.codeInspection.ProblemDescriptor
import com.intellij.codeInspection.ProblemsHolder
import com.intellij.codeInspection.ex.LocalInspectionToolWrapper
import com.intellij.lang.annotation.HighlightSeverity
import com.intellij.openapi.diagnostic.logger
import com.intellij.openapi.progress.EmptyProgressIndicator
import com.intellij.openapi.project.IndexNotReadyException
import com.intellij.openapi.vfs.VirtualFile
import com.intellij.profile.codeInspection.InspectionProjectProfileManager
import com.intellij.psi.PsiElement
import com.intellij.psi.PsiElementVisitor
import com.intellij.psi.PsiFile
import com.intellij.psi.PsiManager
import com.intellij.util.PairProcessor
import java.util.concurrent.CancellationException
import java.util.concurrent.ConcurrentHashMap

/** An inspection that crashed. [toolId] is its short name, or [InspectionRunResult.SWEEP_FAILURE_ID] if it was not one inspection. */
data class FailedInspection(val toolId: String, val error: String)

/** The problems by the short name of the inspection, and the inspections that crashed; those may miss problems. */
class InspectionRunResult(
    private val problems: Map<String, List<ProblemDescriptor>>,
    val failedTools: List<FailedInspection>,
) : Map<String, List<ProblemDescriptor>> by problems {
    override fun equals(other: Any?) = problems == other
    override fun hashCode() = problems.hashCode()
    override fun toString() = if (failedTools.isEmpty()) problems.toString() else "$problems (failedTools=$failedTools)"

    companion object {
        const val SWEEP_FAILURE_ID: String = "<inspection-sweep>"
    }
}

internal suspend fun ScriptContext.inspect(file: VirtualFile, includeInfo: Boolean): InspectionRunResult {
    waitForSmartMode()
    progress("Inspecting ${file.name}")
    val (problems, failures) = smartReadAction {
        // Inside the action, because it starts over when a write action interrupts it.
        val failures = ConcurrentHashMap<String, Throwable>()
        problems(file, includeInfo, failures) to failures
    }
    if (failures.isNotEmpty()) {
        failures.forEach { (tool, error) -> logger<ScriptContext>().warn("The inspection $tool failed on ${file.path}", error) }
        warning("${file.name}: failed inspections, whose problems may be missing: ${failures.keys.sorted().joinToString()}; see failedTools")
    }
    return InspectionRunResult(problems, failures.toSortedMap().map { (tool, error) -> FailedInspection(tool, error.toString()) })
}

private fun ScriptContext.problems(
    file: VirtualFile,
    includeInfo: Boolean,
    failures: MutableMap<String, Throwable>,
): Map<String, List<ProblemDescriptor>> {
    val whole = InspectionRunResult.SWEEP_FAILURE_ID
    val psi = PsiManager.getInstance(project).findFile(file)
    if (psi == null) {
        failures[whole] = IllegalArgumentException("${file.path} is not a file that the IDE can parse")
        return emptyMap()
    }
    val profile = InspectionProjectProfileManager.getInstance(project).currentProfile
    val tools = profile.getAllEnabledInspectionTools(project).map { it.tool }.filterIsInstance<LocalInspectionToolWrapper>()
        .filter { tool ->
            val key = HighlightDisplayKey.find(tool.shortName)
            includeInfo || key == null || profile.getErrorLevel(key, psi).severity >= HighlightSeverity.WEAK_WARNING
        }
        // The new wrapper finds the original registration by the short name, so languages and ids stay the same.
        .mapNotNull { tool ->
            val failed = { error: Throwable -> failures.putIfAbsent(tool.shortName, error); Unit }
            isolated(null, failed) { LocalInspectionToolWrapper(IsolatedInspection(tool.tool, failed)) }
        }
    return isolated(emptyMap(), { failures[whole] = it }) {
        InspectionEngine.inspectEx(
            tools, psi, psi.textRange, psi.textRange,
            /* isOnTheFly = */ false, /* inspectInjectedPsi = */ false, /* ignoreSuppressedElements = */ true,
            EmptyProgressIndicator(), PairProcessor.alwaysTrue(),
        ).mapKeys { it.key.shortName }.filterValues { it.isNotEmpty() }
    }
}

/** Reports what [block] throws, except for what is not the fault of an inspection: a cancellation, dumb mode, no memory. */
private inline fun <T> isolated(fallback: T, failed: (Throwable) -> Unit, block: () -> T): T = try {
    block()
} catch (e: Throwable) {
    // The platform's ProcessCanceledException is a CancellationException.
    if (e is CancellationException || e is IndexNotReadyException || e is OutOfMemoryError) throw e
    failed(e)
    fallback
}

/** The engine stops at the first exception of any visitor, and loses the problems of all the others. */
private class IsolatedInspection(
    private val inner: LocalInspectionTool,
    private val onFailure: (Throwable) -> Unit,
) : LocalInspectionTool() {
    @Volatile
    private var broken = false

    private inline fun <T> guard(fallback: T, block: () -> T): T =
        if (broken) fallback else isolated(fallback, { broken = true; onFailure(it) }, block)

    override fun getShortName(): String = inner.shortName
    override fun getID(): String = inner.id
    override fun getAlternativeID(): String? = inner.alternativeID
    override fun getDisplayName(): String = inner.displayName
    override fun getGroupDisplayName(): String = inner.groupDisplayName
    override fun getStaticDescription(): String? = inner.staticDescription
    override fun getLanguage(): String? = inner.language
    override fun runForWholeFile(): Boolean = inner.runForWholeFile()
    override fun isSuppressedFor(element: PsiElement) = guard(false) { inner.isSuppressedFor(element) }
    override fun isAvailableForFile(file: PsiFile) = guard(false) { inner.isAvailableForFile(file) }
    override fun inspectionStarted(session: LocalInspectionToolSession, isOnTheFly: Boolean) =
        guard(Unit) { inner.inspectionStarted(session, isOnTheFly) }

    override fun inspectionFinished(session: LocalInspectionToolSession, problemsHolder: ProblemsHolder) =
        guard(Unit) { inner.inspectionFinished(session, problemsHolder) }

    override fun buildVisitor(holder: ProblemsHolder, isOnTheFly: Boolean, session: LocalInspectionToolSession): PsiElementVisitor {
        val visitor = guard(PsiElementVisitor.EMPTY_VISITOR) { inner.buildVisitor(holder, isOnTheFly, session) }
        // The engine skips an inspection with exactly this visitor.
        if (visitor === PsiElementVisitor.EMPTY_VISITOR) return visitor
        return object : PsiElementVisitor() {
            override fun visitElement(element: PsiElement) = guard(Unit) { element.accept(visitor) }
        }
    }
}
