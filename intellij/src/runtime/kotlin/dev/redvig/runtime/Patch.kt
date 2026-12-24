/* Copyright 2025-2026 Eugene Petrenko (mcp@jonnyzzz.com); Copyright 2025-2026 JetBrains. Use of this source code is governed by the Apache 2.0 license. */
/* Adapted from mcp-steroid's apply-unified-diff recipe (Apache-2.0), and modified for redvig. */
package dev.redvig.runtime

import com.intellij.openapi.command.writeCommandAction
import com.intellij.openapi.diff.impl.patch.ApplyPatchStatus
import com.intellij.openapi.diff.impl.patch.PatchHunk
import com.intellij.openapi.diff.impl.patch.PatchLine
import com.intellij.openapi.diff.impl.patch.PatchReader
import com.intellij.openapi.diff.impl.patch.apply.GenericPatchApplier
import com.intellij.openapi.editor.Document
import com.intellij.openapi.fileEditor.FileDocumentManager
import com.intellij.openapi.vfs.VfsUtil
import com.intellij.openapi.vfs.VirtualFile
import com.intellij.psi.PsiDocumentManager

/** What [ScriptContext.applyPatch] did to a file: `changed`, `created`, `deleted`, or `unchanged` if it already had the patch. */
data class PatchedFile(val path: String, val change: String)

/** An existing file, with the text it will have; null deletes it. */
private class Edit(val file: VirtualFile, val document: Document, val stamp: Long, val before: String, var after: String?)

internal suspend fun ScriptContext.applyUnifiedDiff(diff: String, dryRun: Boolean): List<PatchedFile> {
    val reader = PatchReader(diff)
    reader.parseAllPatches()
    require(reader.allPatches.isNotEmpty()) { "applyPatch: this is not a unified diff" }
    require(reader.allPatches.size == reader.textPatches.size) { "applyPatch: binary patches are not supported" }

    val problems = ArrayList<String>()
    val edits = LinkedHashMap<String, Edit>()
    val created = LinkedHashMap<String, String>()
    for (patch in reader.textPatches) {
        val name = (if (patch.isDeletedFile) patch.beforeName else patch.afterName) ?: patch.beforeName ?: error("applyPatch: a file has no name")
        val path = projectPath(name) ?: error("The project has no directory")
        val file = findFile(path)
        if (patch.isNewFile) {
            if (file != null || path in created) problems += "$name: already exists" else created[path] = patch.singleHunkPatchText
            continue
        }
        if (patch.beforeName != null && patch.beforeName != name) {
            problems += "$name: renames are not supported"
            continue
        }
        val edit = edits[path] ?: file?.let { edit(it) }?.also { edits[path] = it }
        val text = edit?.after
        when {
            text == null -> problems += "$name: no such text file"
            !edit.file.isWritable -> problems += "$name: read-only"
            else -> {
                val misses = patch.hunks.filter { apply(text, listOf(it)) == null }
                val patched = apply(text, patch.hunks)
                if (patched == null) {
                    problems += "$name: " + (misses.ifEmpty { patch.hunks }).joinToString { "@@ -${it.startLineBefore + 1}" } + " does not match the file"
                } else {
                    edit.after = patched.takeUnless { patch.isDeletedFile }
                }
            }
        }
    }
    require(problems.isEmpty()) { "applyPatch: nothing was changed.\n" + problems.joinToString("\n") }

    if (!dryRun) {
        writeCommandAction(project, "redvig: Apply Patch") {
            edits.values.forEach { check(it.document.modificationStamp == it.stamp) { "applyPatch: nothing was changed. ${it.file.path} was edited meanwhile" } }
            val documents = FileDocumentManager.getInstance()
            for (edit in edits.values) {
                val after = edit.after
                if (after == null) {
                    edit.file.delete(ScriptContext::class.java)
                } else if (after != edit.before) {
                    edit.document.setText(after)
                    PsiDocumentManager.getInstance(project).commitDocument(edit.document)
                    documents.saveDocument(edit.document)
                }
            }
            for ((path, text) in created) {
                val directory = VfsUtil.createDirectories(path.substringBeforeLast('/'))
                VfsUtil.saveText(directory.createChildData(ScriptContext::class.java, path.substringAfterLast('/')), text)
            }
        }
    }
    finishWrites()
    return edits.map { (path, edit) ->
        PatchedFile(path, if (edit.after == null) "deleted" else if (edit.after == edit.before) "unchanged" else "changed")
    } + created.keys.map { PatchedFile(it, "created") }
}

private suspend fun ScriptContext.edit(file: VirtualFile): Edit? = readAction {
    FileDocumentManager.getInstance().getDocument(file)?.let { Edit(file, it, it.modificationStamp, it.text, it.text) }
}

/** The patched text, or null if a hunk does not fit. The platform finds hunks that moved. */
private fun apply(text: String, hunks: List<PatchHunk>): String? {
    val lines = text.lines().size
    return GenericPatchApplier.apply(text, hunks.map { inside(it, lines) })
        ?.takeIf { it.status == ApplyPatchStatus.SUCCESS || it.status == ApplyPatchStatus.ALREADY_APPLIED }?.patchedText
}

/** The platform does not search for a hunk that starts behind the end of the file, so that one starts at the end. */
private fun inside(hunk: PatchHunk, lines: Int): PatchHunk {
    val before = hunk.lines.count { it.type != PatchLine.Type.ADD }
    val shift = hunk.startLineBefore - maxOf(0, lines - before)
    if (shift <= 0) return hunk
    return PatchHunk(
        hunk.startLineBefore - shift, hunk.endLineBefore - shift,
        maxOf(0, hunk.startLineAfter - shift), maxOf(0, hunk.endLineAfter - shift),
    ).also { moved -> hunk.lines.forEach(moved::addLine) }
}
