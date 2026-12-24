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

"$redvig" ide install "$ide"
"$redvig" ide install "$ide" | grep -q 'already up to date' || fail 'a second install changes something'

# No first-run dialogs: they would wait for a user. Java takes the home from the user database, not HOME.
export JAVA_TOOL_OPTIONS="-Duser.home='$HOME' "'-Djb.privacy.policy.text=<!--999.999--> -Djb.consents.confirmation.enabled=false -Didea.trust.all.projects=true -Dide.show.tips.on.startup.default.value=false -Didea.initially.ask.config=never -Dllm.show.ai.promotion.window.on.start=false'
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

expect 'code sees the project' 0 'hello demo' -e 'println("hello " + project.name)'
expect 'a compile error points at the line' 1 'Script.kt:2:1: error' -e 'val a = 1
missing()'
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

# The same command over MCP.
request='{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"ide","arguments":{"args":["run","-e","println(6 * 7)"],"cwd":"'$project'"}}}'
answer=$(printf '%s\n' "$request" | REDVIG_NO_UPDATE=1 "$redvig" mcp)
case "$answer" in *'"isError":false'*) ;; *) fail "MCP: $answer" ;; esac
case "$answer" in *'"text":"42\n"'*) echo 'OK: MCP' ;; *) fail "MCP: $answer" ;; esac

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
act 'keys open a popup' 0 'sent 2 steps' input --window "$frame" 'press:CTRL+N, delay:1500'
act 'keys go to the popup' 0 'sent 4 steps' input --window "$frame" 'type:Greeter, delay:2500, press:ENTER, delay:1500'
expect 'the keys opened a file' 0 'Greeter.java' \
  -e 'println(com.intellij.openapi.fileEditor.FileEditorManager.getInstance(project).selectedFiles.toList())'

# Opening a project. The IDE started without the trust question, so turn it on first.
act 'an open project' 0 'already open: project demo' open "$project"
mkdir -p "$work/two" "$work/three"
echo 'class Two {}' > "$work/two/Two.java"
act 'opening a project' 0 'opened: project two' open "$work/two"
expect 'code runs in the new project' 0 "Module: 'two'" --project two \
  -e 'println(com.intellij.openapi.module.ModuleManager.getInstance(project).modules.toList())'
expect 'the trust question is on' 0 'true' -e 'println(System.setProperty("idea.trust.all.projects", "false"))'
act 'opening leaves the trust question to the user' 1 'Ask the user' open "$work/three"
act 'a screenshot shows the dialog' 0 'modal dialog  "Trust and Open Project' screenshot "$work/dialog.png"
# This test is the user here.
dialog=$(echo "$out" | sed -n 's/^\(w-[0-9a-f]*\)  modal dialog.*/\1/p')
point=$(echo "$out" | sed -n 's/.*JButton "Trust Project" @\([0-9,]*\)/\1/p')
act 'a click answers the dialog' 0 'sent 2 steps' input --window "$dialog" "click:Left@$point, delay:3000"
act 'the project opens after the answer' 0 'project three' windows
case "$out" in *'modal dialog'*) fail "the dialog is still there: $out" ;; esac

request='{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"ide","arguments":{"args":["screenshot"],"cwd":"'$project'"}}}'
answer=$(printf '%s\n' "$request" | REDVIG_NO_UPDATE=1 "$redvig" mcp)
case "$answer" in *'"data":"iVBOR'*'"mimeType":"image/png"'*) echo 'OK: MCP returns an image' ;; *) fail "MCP: $(echo "$answer" | head -c 1000)" ;; esac

kill "$ide_pid"
i=0
while [ -e "$port" ] || [ -e "${port%.json}.sock" ]; do
  i=$((i + 1))
  [ "$i" -lt 60 ] || fail 'the port file or the socket is still there after the IDE ended'
  sleep 1
done
echo 'OK: the port file and the socket go with the IDE'
