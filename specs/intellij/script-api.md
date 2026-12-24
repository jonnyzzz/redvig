# Script API

What a script has in scope when `redvig ide run` or the MCP tool `ide` runs it ([plugin.md](plugin.md)).
The names and signatures are those of devrig, our previous version, where they fit.

The code is the body of a `suspend` function with the receiver `dev.redvig.runtime.ScriptContext`. It runs on a
background thread. An exception ends the run with exit code 1.

- **Before it**, redvig does not wait for indexing: most code that needs indexes uses `smartReadAction`, and
  code that looks at a busy IDE must not wait. Call `waitForSmartMode()` where you need it.
- **After it**, redvig waits until the files that the IDE has saved are on the disk. IDEs newer than 2026.1 can
  write them in the background, and `saveAllDocuments()` returns before that: a caller that reads the files
  right away would see the old or an empty one. redvig does not save documents itself: call `syncDocuments()`.
- **While it runs**, redvig watches dialogs and logged exceptions ([plugin.md](plugin.md)).

The source is in `intellij/src/runtime`, and ships as `redvig-runtime.jar` with redvig, not with the plugin.
It bundles no library, and uses only classes of the platform, so that it works in every JetBrains IDE. A
script itself may use any loaded plugin, such as Java PSI; it does not compile in an IDE without that plugin.

## Imports

These are imported already:

- `com.intellij.openapi.` `application.*`, `command.*`, `editor.*`, `fileEditor.*`, `project.*`, `vfs.*`
- `com.intellij.psi.*`, `com.intellij.psi.search.*`, `com.intellij.psi.search.searches.*`, `com.intellij.psi.util.*`
- `kotlinx.coroutines.*`, `kotlin.time.Duration.Companion.seconds` and `.minutes`

Other imports go to the top of the code; only comments may come before them. The code keeps its line numbers in
compile errors and stack traces. Compile errors also have the columns of the code as it was written.

## Members

| Member | What it does |
|---|---|
| `project: Project` | The project chosen by `--project` or by the working directory |
| `disposable: Disposable` | Parent for listeners and connections; disposed when the code ends |

**Output.** Any thread may print.

| Member | What it does |
|---|---|
| `println(vararg values: Any?)` | The values, separated by spaces |
| `printJson(obj: Any?)` | Indented JSON of maps, collections, arrays, data classes, records, and classes of the script. Any other object is its `toString()`. A string is printed as it is |
| `printCsv(headers, rows, dictColumns = emptySet())` | RFC 4180 with a header line. The values of `dictColumns` are listed once above it, and rows have short ids for them |
| `printToon(value: Any?)` | [TOON](https://github.com/toon-format/spec), shorter than JSON for lists of records with the same keys |
| `printException(message: String, throwable: Throwable)` | The message and the stack trace. The run goes on, and does not fail because of it |
| `progress(message: String)` | Not output: one message a second at most, on the standard error of the CLI. MCP answers leave it out |

**Waiting.**

| Member | What it does |
|---|---|
| `suspend waitForSmartMode()` | Until indexing is over. It may start again right after, so prefer `smartReadAction` |
| `suspend awaitConfiguration(): Boolean` | Until the import of the build and indexing are over. It only waits: start the import first. False if there was nothing to wait for |
| `suspend syncDocuments()` | Commits and saves all documents, waits until they are on the disk, then reads changes of the project from it. Call it before you start a process that reads the files |

**Read and write actions.**

| Member | What it does |
|---|---|
| `suspend readAction { }` | Reads PSI, files, and the project model. It starts over when a write action interrupts it |
| `suspend smartReadAction { }` | The same, with the indexes ready |
| `suspend writeAction { }` | Changes documents, PSI, and files, on the UI thread. For documents of the project, `writeCommandAction(project, "Name") { }` of the platform also makes an undo step |

**Files.**

| Member | What it does |
|---|---|
| `findFile(absolutePath): VirtualFile?` | Null if there is no such file. Reads the state of the file from the disk first, unless it has unsaved changes. In a read or write action it cannot do that, and throws for a file that the IDE does not know yet, so call it outside |
| `findProjectFile(relativePath): VirtualFile?` | The same in the project directory. Takes absolute paths too |
| `suspend findPsiFile(absolutePath)`, `suspend findProjectPsiFile(relativePath): PsiFile?` | Their PSI |
| `suspend findProjectFiles(globPattern): List<VirtualFile>` | Files by a `java.nio` glob, sorted: `*.md` is in the root only, and `**/*.kt` is not. It sees what the IDE knows; call `syncDocuments()` after changes from outside |
| `projectScope()`, `allScope(): GlobalSearchScope` | The project without and with its libraries |

**Inspections.**

| Member | What it does |
|---|---|
| `suspend runInspectionsDirectly(file, includeInfoSeverity = false): InspectionRunResult` | The enabled inspections of the project on one file: a `Map<String, List<ProblemDescriptor>>` by the inspection's short name. It needs no editor and no focus. An inspection that crashes is in `failedTools`, and the others go on. These are inspections, not the compiler: unresolved symbols are not in it |
| `suspend isEditorHighlightingCompleted(file): Boolean` | For the selected editor |
| `suspend waitForEditorHighlighting(file, timeout = 30.seconds): Boolean` | For a file that is open in an editor |
| `suspend getHighlightsWhenReady(file, minSeverityValue = 200, timeout = 30.seconds): List<HighlightInfo>` | What that editor shows, with errors. Empty after the timeout. An IDE window without focus may not highlight |

If inspections crashed or the highlighting did not complete, a warning goes to the standard error, or to the
end of the MCP answer, so that an empty result is not taken for a clean file.

**Patches.**

`suspend applyPatch(patch: String, dryRun: Boolean = false): List<PatchedFile>` applies a unified diff.

- All of it is applied, or nothing: then the exception names the files and hunks that do not fit.
- The platform's patch engine finds hunks that moved, and takes wrong line counts in `@@` lines.
- It changes, creates, and deletes text files, as one step to undo, and saves them. It does not rename.
- `PatchedFile(path, change)` has `changed`, `created`, `deleted`, or `unchanged` for a file that already had the patch.
- `dryRun` only checks.

## Differences from devrig

- `applyPatch` takes a unified diff. devrig had `applyPatch { hunk(...) }`, which needed exact text and which it removed.
- `printToon` follows the TOON specification: `refs[2]{path,line}:` on one line, `- ` before each item of a mixed
  list, and quotes around strings that look like numbers.
- `printJson` and `printCsv` throw when they cannot write a value, and `findProjectFiles` throws for a wrong glob.
  devrig printed a message, or returned nothing.
- `awaitConfiguration()` is new; `Observation.awaitConfiguration(project)` of the platform works as before.
- There is no `isDisposed`: a coroutine that ends with the script needs none.
- Imports must be at the top. devrig took them from anywhere.
