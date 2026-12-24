<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Intentions and actions at a place in the code

List what the light bulb offers at a place, apply it, and run a menu action by its ID.

Use this when the IDE has a change for you that no guide describes: "Convert to record", "Add missing import", "Replace loop with
stream". For a refactoring that has a guide, use that one: an action often opens a dialog.

## List the offers, and apply one

First print them. Then set `apply` to the text of the one that you want.

```kotlin
import com.intellij.codeInsight.daemon.impl.ShowIntentionsPass
import com.intellij.codeInsight.intention.impl.ShowIntentionActionsHandler
import com.intellij.openapi.fileEditor.FileEditorManager
import com.intellij.openapi.fileEditor.OpenFileDescriptor

val file = findProjectPsiFile("src/demo/PoliteGreeter.java") ?: error("no such file")
val anchor = "text +"
val apply: String? = null

val offset = readAction { file.text.indexOf(anchor) }
check(offset >= 0) { "no '$anchor' in the file" }
val editor = withContext(Dispatchers.EDT) {
    val place = OpenFileDescriptor(project, file.virtualFile, offset)
    FileEditorManager.getInstance(project).openTextEditor(place, true) ?: error("no text editor")
}
waitForEditorHighlighting(file.virtualFile)
val offers = readAction {
    val found = ShowIntentionsPass.getActionsToShow(editor, file)
    (found.errorFixesToShow + found.inspectionFixesToShow + found.intentionsToShow).map { it.action }
}
val texts = readAction { offers.map { it.text } }
println(texts.joinToString("\n"))

if (apply != null) {
    val action = offers[texts.indexOf(apply).also { check(it >= 0) { "no offer '$apply'" } }]
    withContext(Dispatchers.EDT) {
        ShowIntentionActionsHandler.chooseActionAndInvoke(file, editor, action, apply)
    }
    syncDocuments()
    println("applied: $apply")
}
```

## Run an action by its ID

`ide guide find-api` finds the ID.

```kotlin
import com.intellij.ide.DataManager
import com.intellij.openapi.actionSystem.ActionManager
import com.intellij.openapi.actionSystem.ActionPlaces
import com.intellij.openapi.actionSystem.ActionUiKind
import com.intellij.openapi.actionSystem.AnActionEvent
import com.intellij.openapi.actionSystem.ex.ActionUtil
import com.intellij.openapi.fileEditor.FileEditorManager

val id = "ReformatCode"
val action = ActionManager.getInstance().getAction(id) ?: error("no action $id")
withContext(Dispatchers.EDT) {
    val editor = FileEditorManager.getInstance(project).selectedTextEditor ?: error("open a file first")
    val context = DataManager.getInstance().getDataContext(editor.contentComponent)
    val event = AnActionEvent.createEvent(context, null, ActionPlaces.UNKNOWN, ActionUiKind.NONE, null)
    val result = ActionUtil.performAction(action, event)
    println(if (result.isPerformed) "done" else "not done: $result")
}
```

An action takes its target from the editor and the caret. When it is disabled there, nothing happens: check that the result is what
you expect. Many actions go on after the call returns.
