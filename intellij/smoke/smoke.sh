#!/bin/sh
# The plugin and `redvig ide` in a real IDE (specs/intellij/plugin.md, § Tests). Linux, under Xvfb.
#
# Usage: smoke.sh IDE_DIR REDVIG MODULE_ZIP
# IDE_DIR is an unpacked IntelliJ IDEA. Everything the IDE writes goes to a new, temporary home.
set -eu

ide=$(cd "$1" && pwd) redvig=$(realpath "$2") module=$(realpath "$3")
work=$(mktemp -d)
export HOME="$work/home one" REDVIG_MODULE_INTELLIJ="$work/module/redvig/lib/redvig.jar"
unset XDG_CONFIG_HOME XDG_DATA_HOME XDG_CACHE_HOME
project="$work/demo"
unzip -q "$module" -d "$work/module"
mkdir -p "$HOME" "$project/src/demo" "$project/.idea"

fail() {
  echo "FAIL: $*" >&2
  echo "--- the last lines of idea.log" >&2
  find "$HOME/.cache/JetBrains" -name idea.log -exec tail -n 60 {} + >&2 2>/dev/null || true
  exit 1
}

cat > "$project/src/demo/Greeter.java" <<'J'
package demo;
public class Greeter {
    public String greet() { return "hi"; }
}
J
cat > "$project/src/demo/Main.java" <<'J'
package demo;
public class Main {
    public static void main(String[] args) { System.out.println(new Greeter().greet()); }
}
J
cat > "$project/demo.iml" <<'J'
<module type="JAVA_MODULE" version="4"><component name="NewModuleRootManager">
  <content url="file://$MODULE_DIR$"><sourceFolder url="file://$MODULE_DIR$/src" isTestSource="false"/></content>
  <orderEntry type="sourceFolder" forTests="false"/>
</component></module>
J
cat > "$project/.idea/modules.xml" <<'J'
<project version="4"><component name="ProjectModuleManager"><modules>
  <module fileurl="file://$PROJECT_DIR$/demo.iml" filepath="$PROJECT_DIR$/demo.iml"/>
</modules></component></project>
J

# The IDE starts here, also for guides.sh.
"$redvig" ide install "$ide"
"$redvig" ide install "$ide" | grep -q 'already up to date' || fail 'a second install changes something'

# No first-run dialogs: they would wait for a user. Java takes the home from the user database, not HOME.
export JAVA_TOOL_OPTIONS="-Duser.home='$HOME' "'-Djb.privacy.policy.text=<!--999.999--> -Djb.consents.confirmation.enabled=false -Didea.trust.all.projects=true -Dide.show.tips.on.startup.default.value=false -Didea.initially.ask.config=never -Dllm.show.ai.promotion.window.on.start=false'
Xvfb :99 -screen 0 1280x1024x24 -nolisten tcp > "$work/xvfb.out" 2>&1 &
display=$!
ide_pid=
finish() {
  [ -z "$ide_pid" ] || kill "$ide_pid" 2>/dev/null || true
  # An IDE that never wrote its port file ends with the display.
  kill "$display" 2>/dev/null || true
  wait "$display" 2>/dev/null || true
  # Again if needed: the browser processes of the IDE may still write their cache.
  rm -rf "$work" 2>/dev/null || { sleep 5; rm -rf "$work"; } || echo "left behind: $work" >&2
}
trap finish EXIT

# mcp ARGS_JSON: calls the tool `ide` over MCP, from a server that ends with the call.
mcp() {
  request='{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"ide","arguments":{"args":['$1'],"cwd":"'$project'"}}}'
  printf '%s\n' "$request" | REDVIG_NO_UPDATE=1 REDVIG_NO_TELEMETRY=1 "$redvig" mcp
}

while [ ! -e /tmp/.X11-unix/X99 ]; do kill -0 "$display" || fail 'no display'; sleep 0.1; done
answer=$(DISPLAY=:99 mcp '"start","'"$ide"'","."')
unset JAVA_TOOL_OPTIONS
case "$answer" in *'is starting from'*'"isError":false'*) ;; *) fail "start: $answer" ;; esac

started=$(date +%s)
until "$redvig" ide 2>/dev/null | grep -q 'project demo'; do
  [ $(($(date +%s) - started)) -lt 300 ] || fail 'the IDE did not open the project in 300 s'
  sleep 2
done
echo "the project is open after $(($(date +%s) - started)) s"
"$redvig" ide
port=$(ls "$HOME"/.redvig/ide/*.json)
ide_pid=$(basename "$port" .json)
echo 'OK: an IDE that `ide start` started over MCP outlives the server'
"$redvig" ide start "$ide" | grep -q "already runs, pid $ide_pid\$" || fail 'ide start does not see the running IDE'
"$redvig" ide start "$ide" "$project" 2>&1 | grep -q "redvig ide open --pid $ide_pid " || fail 'ide start does not point to ide open'
[ "$(stat -c %a "$HOME/.redvig/ide")" = 700 ] || fail 'others can reach the socket'

# expect NAME CODE TEXT ARG...: `ide run` exits with CODE, and its output has TEXT.
expect() {
  name=$1 code=$2 text=$3 got=0
  shift 3
  out=$(cd "$project" && "$redvig" ide run "$@" 2>&1) || got=$?
  [ "$got" = "$code" ] || fail "$name: exit $got, not $code: $out"
  case "$out" in *"$text"*) echo "OK: $name" ;; *) fail "$name: no '$text' in: $out" ;; esac
}

# The checks
expect 'code sees the project' 0 'hello demo' -e 'println("hello " + project.name)'
expect 'a compile error points at the line' 1 'Script.kt:2:1: error' -e 'val a = 1
missing()'
expect 'and at the column, behind an import' 1 'Script.kt:1:24: error' -e 'import java.util.Date; missing()'
expect 'an exception has its stack trace' 1 'IllegalStateException: boom' -e 'error("boom")'
expect 'long code is cancelled' 1 'cancelled after' --timeout 15 -e 'delay(100000)'

cat > "$work/rename.kt" <<'K'
import com.intellij.psi.JavaPsiFacade
import com.intellij.psi.search.GlobalSearchScope
import com.intellij.psi.search.searches.ReferencesSearch
import com.intellij.refactoring.rename.RenameProcessor

val method = smartReadAction(project) {
    JavaPsiFacade.getInstance(project).findClass("demo.Greeter", GlobalSearchScope.projectScope(project))!!
        .findMethodsByName("greet", false).single()
}
println("usages: " + smartReadAction(project) { ReferencesSearch.search(method).findAll().size })
withContext(Dispatchers.EDT) {
    RenameProcessor(project, method, "welcome", false, false).run()
    com.intellij.openapi.fileEditor.FileDocumentManager.getInstance().saveAllDocuments()
}
K
expect 'a rename refactoring' 0 'usages: 1' "$work/rename.kt"
grep -q 'new Greeter().welcome()' "$project/src/demo/Main.java" || fail 'the rename did not change the caller'

# The helpers of a script (specs/intellij/script-api.md).
cat > "$project/src/demo/Bad.java" <<'J'
package demo;
class Bad {
    int f(int x) { x = x; return x; }
}
J
printf 'one\r\ntwo\r\n' > "$project/crlf.txt"
cat > "$work/helpers.kt" <<'K'
import com.intellij.openapi.util.Disposer
import java.nio.file.Files
import java.nio.file.Path

val base = Path.of(project.basePath!!)
val crlf = base.resolve("crlf.txt")
Disposer.register(disposable) { Files.writeString(base.resolve("disposed"), "") }

// Files that change outside of the IDE.
val note = base.resolve("note.txt")
Files.writeString(note, "one")
check(findProjectFile("note.txt")!!.length == 3L)
Files.writeString(note, "three")
check(String(findFile(note.toString())!!.contentsToByteArray()) == "three")
Files.delete(note)
check(findProjectFile("note.txt") == null)
check(findProjectFiles("src/**/G*.java").map { it.name } == listOf("Greeter.java"))
check(findProjectPsiFile("src/demo/Greeter.java")!!.language.id == "JAVA")

// Documents, and files that the IDE does not know yet.
val bad = findProjectFile("src/demo/Bad.java")!!
val document = readAction { FileDocumentManager.getInstance().getDocument(bad)!! }
writeCommandAction(project, "Edit") { document.insertString(0, "// edited\n") }
Files.writeString(base.resolve("src/demo/New.java"), "package demo; class New {}")
syncDocuments()
check(Files.readString(base.resolve("src/demo/Bad.java")).startsWith("// edited"))
check(smartReadAction { FilenameIndex.getVirtualFilesByName("New.java", projectScope()).size } == 1)

// Waiting.
val dumb = DumbService.getInstance(project)
dumb.queueTask(object : DumbModeTask() {
    override fun performInDumbMode(indicator: com.intellij.openapi.progress.ProgressIndicator) = Thread.sleep(1000)
})
while (!dumb.isDumb) delay(10)
waitForSmartMode()
check(!dumb.isDumb)
awaitConfiguration()

// Inspections.
val problems = runInspectionsDirectly(bad)
check("SillyAssignment" in problems && problems.failedTools.isEmpty()) { problems }
check(runInspectionsDirectly(bad.parent).failedTools.size == 1)
withContext(Dispatchers.EDT) { FileEditorManager.getInstance(project).openFile(bad, true) }
check(getHighlightsWhenReady(bad).any { "assigned to itself" in it.description }) { "no highlights" }

// Patches.
val diff = """
--- a/crlf.txt
+++ b/crlf.txt
@@ -5,2 +5,2 @@
 one
-two
+TWO
--- /dev/null
+++ b/new/n.txt
@@ -0,0 +1 @@
+first
""".trim()
applyPatch(diff, dryRun = true)
check("two" in Files.readString(crlf))
check(applyPatch(diff).map { it.change } == listOf("changed", "created"))
check(Files.readString(crlf) == "one\r\nTWO\r\n" && Files.readString(base.resolve("new/n.txt")).trim() == "first")
val wrong = "--- a/crlf.txt\n+++ b/crlf.txt\n@@ -1 +1 @@\n-one\n+eins\n--- a/new/n.txt\n+++ b/new/n.txt\n@@ -1 +1 @@\n-second\n+zwei\n"
check("n.txt: @@ -1" in runCatching { applyPatch(wrong) }.exceptionOrNull()!!.message!!)
check(Files.readString(crlf).startsWith("one"))

data class Row(val name: String, val size: Int)
printToon(listOf(Row("a", 1), Row("b", 2)))
K
expect 'the script helpers' 0 '[2]{name,size}:
  a,1
  b,2' "$work/helpers.kt"
[ -e "$project/disposed" ] || fail 'the disposable of the script was not disposed'

# The same command over MCP.
answer=$(mcp '"run","-e","progress(project.name); println(6 * 7)"')
case "$answer" in *'"isError":false'*) ;; *) fail "MCP: $answer" ;; esac
case "$answer" in *'"text":"42\n"'*) echo 'OK: MCP' ;; *) fail "MCP: $answer" ;; esac

# Dialogs, logged exceptions, and cancelling.
yes_no='withContext(Dispatchers.EDT) { com.intellij.openapi.ui.Messages.showYesNoDialog("Really delete it?", "Question", null) }
println("answered")'
expect 'a dialog of the code is cancelled' 1 'modal dialog "Question"
  Really delete it?
  [Yes] [No]
ide: stopped' -e "$yes_no"
case "$out" in *answered*) fail "the code went on after its dialog: $out" ;; esac
# close_dialog TITLE: ends a dialog that redvig left open, as the user would.
close_dialog() {
  expect "code may handle the dialog $1" 0 'closed 1' --allow-dialogs -e 'withContext(Dispatchers.EDT + ModalityState.any().asContextElement()) {
    println("closed " + java.awt.Window.getWindows().filter { it.isShowing && (it as? java.awt.Dialog)?.title == "'"$1"'" }.onEach { it.dispose() }.size)
}'
}
# java.beans calls show(), so no class of the code does: as when the user or the platform opens it.
expect 'a dialog of others stays open' 1 'It is still open. Ask the user' -e '
withContext(Dispatchers.EDT) {
    val dialog = javax.swing.JDialog(com.intellij.openapi.wm.WindowManager.getInstance().getFrame(project), "Theirs", true)
    dialog.add(javax.swing.JTextField("a secret"))
    dialog.setSize(300, 200)
    javax.swing.SwingUtilities.invokeLater(java.beans.EventHandler.create(Runnable::class.java, dialog, "show"))
}
delay(100000)'
case "$out" in *secret*) fail "the report has what is typed: $out" ;; esac
expect 'nothing runs while a dialog is open' 1 'modal dialog "Theirs"
ide: nothing ran' -e 'println("ran")'
close_dialog Theirs
expect 'a trust dialog stays open' 1 'It is still open. Ask the user' -e '
class TrustProjectDialog : com.intellij.openapi.ui.DialogWrapper(project) {
    init { title = "Trust"; init() }
    override fun createCenterPanel() = javax.swing.JLabel("Trust this project?")
}
withContext(Dispatchers.EDT) { TrustProjectDialog().show() }'
close_dialog Trust
expect 'modal progress does not stop the code, and logged exceptions are reported' 0 'IllegalStateException: logged boom' -e '
import com.intellij.platform.ide.progress.runWithModalProgressBlocking
withContext(Dispatchers.EDT) { runWithModalProgressBlocking(project, "Working") { delay(2500) } }
com.intellij.openapi.diagnostic.Logger.getInstance("redvig.smoke").error("smoke", IllegalStateException("logged boom"))'

# hangs NAME: code that says in files when it starts and when it is cancelled.
hangs() {
  echo "try { java.io.File(\"$work/$1.started\").createNewFile(); delay(100000) } finally { java.io.File(\"$work/$1.cancelled\").createNewFile() }"
}
# appears FILE SECONDS
appears() {
  i=0
  while [ ! -e "$work/$1" ]; do
    i=$((i + 1))
    [ "$i" -le $(($2 * 10)) ] || fail "no $1 after $2 s"
    sleep 0.1
  done
}
hangs mcp > "$work/mcp.kt"
mkfifo "$work/mcp.in"
REDVIG_NO_UPDATE=1 REDVIG_NO_TELEMETRY=1 "$redvig" mcp < "$work/mcp.in" > "$work/mcp.out" 2>&1 &
mcp=$!
exec 3> "$work/mcp.in"
echo '{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"ide","arguments":{"args":["run","'"$work"'/mcp.kt"],"cwd":"'"$project"'"}}}' >&3
(cd "$project" && exec "$redvig" ide run -e "$(hangs killed)") > /dev/null 2>&1 &
cli=$!
appears mcp.started 60
appears killed.started 60
echo '{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":7}}' >&3
kill -9 "$cli"
appears mcp.cancelled 5
appears killed.cancelled 5
echo '{"jsonrpc":"2.0","id":8,"method":"ping"}' >&3
exec 3>&-
wait "$mcp"
[ "$(cat "$work/mcp.out")" = '{"id":8,"jsonrpc":"2.0","result":{}}' ] || fail "a cancelled call: $(cat "$work/mcp.out")"
echo 'OK: cancelling a call and killing redvig stop the code'

# act NAME CODE TEXT ARG...: the same for the other actions of `ide`.
act() {
  name=$1 code=$2 text=$3 got=0
  shift 3
  out=$(cd "$project" && "$redvig" ide "$@" 2>&1) || got=$?
  [ "$got" = "$code" ] || fail "$name: exit $got, not $code: $out"
  case "$out" in *"$text"*) echo "OK: $name" ;; *) fail "$name: no '$text' in: $out" ;; esac
}

act 'the windows' 0 'project demo' windows
frame=$(echo "$out" | sed -n 's/^  \(w-[0-9a-f]*\)  frame.*project demo.*/\1/p')
act 'a screenshot has the points of components' 0 'ActionButton "Search Everywhere" @' screenshot "$work/demo.png"
[ "$(head -c 4 "$work/demo.png" | tail -c 3)" = PNG ] || fail 'the screenshot is not a PNG'
act 'a wrong window' 1 'no window w-0 is open' screenshot --window w-0
act 'a wrong step' 1 "bad input step 'jump:1'" input --window "$frame" 'press:ESC, jump:1'
# Again if needed: the IDE opens a tab of its own, such as "Trial", at any time, and that closes the popup.
opened='println(com.intellij.openapi.fileEditor.FileEditorManager.getInstance(project).selectedFiles.toList())'
for try in 1 2 3; do
  act "keys open a popup, try $try" 0 'sent 4 steps' input --window "$frame" 'press:ESC, delay:300, press:CTRL+N, delay:1500'
  act 'keys go to the popup' 0 'sent 4 steps' input --window "$frame" 'type:Greeter, delay:2500, press:ENTER, delay:1500'
  case "$(cd "$project" && "$redvig" ide run -e "$opened" 2>&1)" in *Greeter.java*) break ;; esac
done
expect 'the keys opened a file' 0 'Greeter.java' -e "$opened"

# Opening a project. The IDE started without the trust question, so turn it on first.
act 'an open project' 0 'already open: project demo' open "$project"
mkdir -p "$work/two" "$work/three"
echo 'class Two {}' > "$work/two/Two.java"
act 'opening a project' 0 'opened: project two' open "$work/two"
expect 'code runs in the new project' 0 "Module: 'two'" --project two \
  -e 'println(com.intellij.openapi.module.ModuleManager.getInstance(project).modules.toList())'
expect 'the trust question is on' 0 'true' -e 'println(System.setProperty("idea.trust.all.projects", "false"))'
act 'opening leaves the trust question to the user' 1 'Ask the user' open "$work/three"
case "$out" in *"Trust and Open Project 'three'?"*) ;; *) fail "the question is missing: $out" ;; esac
act 'a screenshot shows the dialog' 0 "Trust and Open Project 'three'?" screenshot "$work/dialog.png"
dialog=$(echo "$out" | sed -n 's/^\(w-[0-9a-f]*\)  modal dialog.*/\1/p')
point=$(echo "$out" | sed -n 's/.*JButton "Trust Project" @\([0-9,]*\)/\1/p')
act 'input does not answer the trust question' 1 'only the user may answer' input --window "$dialog" "click:Left@$point"
act 'nor through another window' 1 'only the user may answer' input --window "$frame" 'press:ENTER'
act 'the question is still open' 0 "$dialog  modal dialog" windows
# This test is the user here.
expect 'the user trusts the project' 0 'clicked' --allow-dialogs -e '
fun find(c: java.awt.Component): javax.swing.JButton? =
  if (c is javax.swing.JButton && c.text == "Trust Project") c
  else (c as? java.awt.Container)?.components?.firstNotNullOfOrNull { find(it) }
val button = java.awt.Window.getWindows().filter { it.isShowing }.firstNotNullOf { find(it) }
javax.swing.SwingUtilities.invokeLater { button.doClick() }
delay(3000)
println("clicked")'
act 'the project opens after the answer' 0 'project three' windows
case "$out" in *'modal dialog'*) fail "the dialog is still there: $out" ;; esac
expect 'code opens a dialog and leaves it' 0 'opened' --allow-dialogs -e '
com.intellij.openapi.application.ApplicationManager.getApplication().invokeLater {
  com.intellij.openapi.ui.Messages.showOkCancelDialog(project, "Go on?", "Smoke Question", "Go", "Stop", null)
}
delay(2000)
println("opened")'
act 'a screenshot of that dialog' 0 'Smoke Question' screenshot "$work/question.png"
dialog=$(echo "$out" | sed -n 's/^\(w-[0-9a-f]*\)  modal dialog.*/\1/p')
point=$(echo "$out" | sed -n 's/.*JButton "Go" @\([0-9,]*\)/\1/p')
act 'a click answers the dialog' 0 'sent 2 steps' input --window "$dialog" "click:Left@$point, delay:2000"
act 'the dialog is closed' 0 'project demo' windows
case "$out" in *'modal dialog'*) fail "the dialog is still there: $out" ;; esac

request='{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"ide","arguments":{"args":["screenshot"],"cwd":"'$project'"}}}'
answer=$(printf '%s\n' "$request" | REDVIG_NO_UPDATE=1 REDVIG_NO_TELEMETRY=1 "$redvig" mcp)
case "$answer" in *'"data":"iVBOR'*'"mimeType":"image/png"'*) echo 'OK: MCP returns an image' ;; *) fail "MCP: $(echo "$answer" | head -c 1000)" ;; esac

kill "$ide_pid"
i=0
while [ -e "$port" ] || [ -e "${port%.json}.sock" ]; do
  i=$((i + 1))
  [ "$i" -lt 60 ] || fail 'the port file or the socket is still there after the IDE ended'
  sleep 1
done
echo 'OK: the port file and the socket go with the IDE'
