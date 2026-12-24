/* Copyright 2025-2026 Eugene Petrenko (mcp@jonnyzzz.com); Copyright 2025-2026 JetBrains. Use of this source code is governed by the Apache 2.0 license. */
/* Adapted from mcp-steroid's McpScriptContextImpl.kt (Apache-2.0), and modified for redvig. */
package dev.redvig.runtime

import com.intellij.codeInsight.daemon.impl.DaemonCodeAnalyzerEx
import com.intellij.codeInsight.daemon.impl.HighlightInfo
import com.intellij.openapi.application.EDT
import com.intellij.openapi.fileEditor.FileDocumentManager
import com.intellij.openapi.fileEditor.FileEditorManager
import com.intellij.openapi.fileEditor.TextEditor
import com.intellij.openapi.vfs.VirtualFile
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

internal suspend fun ScriptContext.highlightingCompleted(file: VirtualFile): Boolean {
    val editor = withContext(Dispatchers.EDT) { FileEditorManager.getInstance(project).getSelectedEditor(file) } ?: return false
    return readAction { DaemonCodeAnalyzerEx.isHighlightingCompleted(editor, project) }
}

internal suspend fun ScriptContext.awaitHighlighting(file: VirtualFile, timeout: Duration): Boolean {
    waitForSmartMode()
    val editor = withContext(Dispatchers.EDT) {
        FileEditorManager.getInstance(project).getEditors(file).firstOrNull { it is TextEditor }
    }
    if (editor == null) {
        warning("${file.name} is not open in a text editor, so nothing highlights it")
        return false
    }
    progress("Waiting for the highlighting of ${file.name}")
    val completed = withTimeoutOrNull(timeout) {
        while (!withContext(Dispatchers.EDT) { DaemonCodeAnalyzerEx.isHighlightingCompleted(editor, project) }) delay(50.milliseconds)
        true
    } ?: false
    if (!completed) warning("The highlighting of ${file.name} did not complete in $timeout; runInspectionsDirectly needs no focused window")
    return completed
}

internal suspend fun ScriptContext.highlights(file: VirtualFile, minSeverity: Int): List<HighlightInfo> = readAction {
    val found = ArrayList<HighlightInfo>()
    FileDocumentManager.getInstance().getDocument(file)?.let { document ->
        DaemonCodeAnalyzerEx.processHighlights(document, project, null, 0, document.textLength) { info ->
            if (info.severity.myVal >= minSeverity) found += info
            true
        }
    }
    found
}
