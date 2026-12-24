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
export JAVA_TOOL_OPTIONS="-Duser.home='$HOME' "'-Djb.privacy.policy.text=<!--999.999--> -Djb.consents.confirmation.enabled=false -Didea.trust.all.projects=true -Dide.show.tips.on.startup.default.value=false -Didea.initially.ask.config=never'
xvfb-run -a "$ide/bin/idea" "$project" > "$work/ide.out" 2>&1 &
launcher=$!
unset JAVA_TOOL_OPTIONS
ide_pid=
finish() {
  [ -z "$ide_pid" ] || kill "$ide_pid" 2>/dev/null || true
  kill "$launcher" 2>/dev/null || true
  wait "$launcher" 2>/dev/null || true
  rm -rf "$work"
}
trap finish EXIT

started=$(date +%s)
until "$redvig" ide 2>/dev/null | grep -q 'project demo'; do
  [ $(($(date +%s) - started)) -lt 300 ] || { cat "$work/ide.out" >&2; fail 'the IDE did not open the project in 300 s'; }
  sleep 2
done
echo "the project is open after $(($(date +%s) - started)) s"
"$redvig" ide
port=$(ls "$HOME"/.redvig/ide/*.json)
ide_pid=$(basename "$port" .json)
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
request='{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"ide","arguments":{"args":["run","-e","progress(project.name); println(6 * 7)"],"cwd":"'$project'"}}}'
answer=$(printf '%s\n' "$request" | REDVIG_NO_UPDATE=1 "$redvig" mcp)
case "$answer" in *'"isError":false'*) ;; *) fail "MCP: $answer" ;; esac
case "$answer" in *'"text":"42\n"'*) echo 'OK: MCP' ;; *) fail "MCP: $answer" ;; esac

kill "$ide_pid"
i=0
while [ -e "$port" ] || [ -e "${port%.json}.sock" ]; do
  i=$((i + 1))
  [ "$i" -lt 60 ] || fail 'the port file or the socket is still there after the IDE ended'
  sleep 1
done
echo 'OK: the port file and the socket go with the IDE'
