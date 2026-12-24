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
export JAVA_TOOL_OPTIONS="-Duser.home='$HOME' "'-Djb.privacy.policy.text=<!--999.999--> -Djb.consents.confirmation.enabled=false -Didea.trust.all.projects=true -Dide.show.tips.on.startup.default.value=false -Didea.initially.ask.config=never'
Xvfb :99 -nolisten tcp > "$work/xvfb.out" 2>&1 &
display=$!
ide_pid=
finish() {
  [ -z "$ide_pid" ] || kill "$ide_pid" 2>/dev/null || true
  # An IDE that never wrote its port file ends with the display.
  kill "$display" 2>/dev/null || true
  wait "$display" 2>/dev/null || true
  rm -rf "$work"
}
trap finish EXIT

# mcp ARGS_JSON: calls the tool `ide` over MCP, from a server that ends with the call.
mcp() {
  request='{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"ide","arguments":{"args":['$1'],"cwd":"'$project'"}}}'
  printf '%s\n' "$request" | REDVIG_NO_UPDATE=1 "$redvig" mcp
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
answer=$(mcp '"run","-e","println(6 * 7)"')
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
