# The guides of `redvig ide guide` in a real IDE (specs/intellij/guides.md, § Tests). //intellij:guides_smoke puts this
# between the parts of smoke.sh that start the IDE, and appends the wrapped examples of all guides.
# shellcheck shell=sh disable=SC2154

cat > "$project/src/demo/Greeter.java" <<'J'
package demo;

public interface Greeter {
    String greet(String name);
}
J
cat > "$project/src/demo/PoliteGreeter.java" <<'J'
package demo;

import java.util.ArrayList;

public class PoliteGreeter implements Greeter {
    private String prefix;
    private int unused;

    public PoliteGreeter(String prefix) {
        this.prefix = prefix;
    }

    public String getPrefix() { return prefix; }

    @Override
    public String greet(String name) {
        String text = prefix + ", " + name;
        return text + "!";
    }
}
J
cat > "$project/src/demo/Main.java" <<'J'
package demo;

public class Main {
    public static void main(String[] args) {
        Greeter greeter = newGreeter();
        System.out.println(greeter.greet("World"));
    }

    private static PoliteGreeter newGreeter() {
        return new PoliteGreeter("Hello");
    }
}
J
mkdir -p "$project/test/demo"
cat > "$project/test/demo/GreeterTest.java" <<'J'
package demo;

import org.junit.Assert;
import org.junit.Test;

public class GreeterTest {
    @Test
    public void greets() {
        Assert.assertEquals("Hello, World!", new PoliteGreeter("Hello").greet("World"));
    }

    @Test
    public void fails() {
        Assert.assertEquals("Hi", new PoliteGreeter("Hello").getPrefix());
    }
}
J
echo '# Demo' > "$project/README.md"
# Prints a library entry for the first JAR in the IDE with one of the names: they differ between versions.
library() {
  jar=$(find "$ide" \( -name "$1" -o -name "$2" \) | head -n 1)
  [ -n "$jar" ] || { find "$ide" -name '*junit*.jar' >&2; fail "the IDE has no $1"; }
  echo "<orderEntry type=\"module-library\"><library><CLASSES><root url=\"jar://$jar!/\"/></CLASSES></library></orderEntry>"
}
junit=$(library intellij.libraries.junit4.jar junit4.jar)
hamcrest=$(library intellij.libraries.hamcrest.jar 'hamcrest*.jar')
cat > "$project/demo.iml" <<J
<module type="JAVA_MODULE" version="4"><component name="NewModuleRootManager" inherit-compiler-output="true">
  <content url="file://\$MODULE_DIR\$">
    <sourceFolder url="file://\$MODULE_DIR\$/src" isTestSource="false"/>
    <sourceFolder url="file://\$MODULE_DIR\$/test" isTestSource="true"/>
  </content>
  <orderEntry type="inheritedJdk"/><orderEntry type="sourceFolder" forTests="false"/>
  $junit
  $hamcrest
</component></module>
J
cat > "$project/.idea/misc.xml" <<'J'
<project version="4"><component name="ProjectRootManager"><output url="file://$PROJECT_DIR$/out"/></component></project>
J

#--- The IDE starts here ---

# All examples in one run of the compiler that `ide run` uses, against the classpath of this IDE.
compile_all() {
  mkdir "$work/examples"
  awk -v to="$work/examples/" 'on && /^\/\/\/\/ / { file = to $2; next } on { print > file } /^#--- The examples ---$/ { on = 1 }' "$0"
  "$redvig" ide run -e 'println(dev.redvig.intellij.IdeClassLoaders.classpath().joinToString(":"))' > "$work/classpath"
  {
    printf -- '-classpath "%s:%s"\n' "$work/module/redvig-runtime.jar" "$(cat "$work/classpath")"
    printf -- '-jdk-home "%s" -d "%s"\n' "$ide/jbr" "$work/examples.jar"
    echo '-jvm-target 21 -no-stdlib -no-reflect -nowarn -module-name examples'
    printf '"%s"\n' "$work/examples"/*.kt
  } > "$work/arguments"
  kotlinc="$ide/plugins/Kotlin/kotlinc/lib"
  "$ide/jbr/bin/java" -Xmx2g -cp "$kotlinc/kotlin-preloader.jar" org.jetbrains.kotlin.preloading.Preloader \
    -cp "$kotlinc/kotlin-compiler.jar" org.jetbrains.kotlin.cli.jvm.K2JVMCompiler "@$work/arguments" > "$work/compiler" 2>&1 ||
    fail "examples do not compile (NAME_N.kt is example N of NAME.md, with its line numbers):
$(sed "s|$work/examples/||" "$work/compiler")"
  echo "OK: $(find "$work/examples" -name '*.kt' | wc -l) examples compile, $(grep -c '^//// skipped' "$0") skipped"
  grep '^//// skipped' "$0"
}

# example GUIDE N TEXT [SED]: example N of a guide, as redvig prints it and changed by SED, runs, and its output has TEXT.
example() {
  file="$work/$1-$2.kt"
  "$redvig" ide guide "$1" | awk -v n="$2" '/^```kotlin/ { i++; on = i == n; next } /^```/ { on = 0 } on' | sed "${4:-}" > "$file"
  [ -s "$file" ] || fail "guide $1 has no example $2"
  expect "guide $1, example $2" 0 "$3" "$file"
}

# has PATH TEXT: a change is on the disk.
has() { grep -qF -- "$2" "$project/$1" || fail "$1 has no '$2': $(cat "$project/$1")"; }

[ "$("$redvig" ide guide | grep -c '^  ')" -gt 30 ] || fail 'the list of the guides is short'
compile_all

# The guides build on each other: first what reads, then the debugger, then what changes the code.
# The user would choose the JDK (`ide guide project-model`).
expect 'the project has a JDK' 0 'JDK set' -e '
val sdk = com.intellij.openapi.projectRoots.JavaSdk.getInstance().createJdk("jbr", "'"$ide"'/jbr", false)
writeAction {
    com.intellij.openapi.projectRoots.ProjectJdkTable.getInstance().addJdk(sdk)
    com.intellij.openapi.roots.ProjectRootManager.getInstance(project).projectSdk = sdk
}
println("JDK set")'
example connect 1 'ready: [demo]'
example build 1 OK
example inspections 1 'PoliteGreeter.java:6 [FieldMayBeFinal]'
example navigate 2 Main.java
example tests 1 'expected: Hi'
example test-results 1 'actual:   Hello'
example run 2 'created Main'
example run 3 'Hello, World!'
example breakpoints 1 'PoliteGreeter.java:17'
example debug 1 'PoliteGreeter.java:17'
example debug-values 1 'prefix = '
example debug-values 2 'prefix.length() = 5'
example debug 2 'stopped 1 sessions'
example breakpoints 4 'removed 1' 's|^val remove:.*|val remove = "PoliteGreeter.java"|'
example files 5 changed
has src/demo/Greeter.java 'The greeting for one person'
example structural-replace 1 'replaced 1' 's/^val replace = false/val replace = true/'
has src/demo/Main.java 'Logger.getGlobal().info('
example rename 1 renamed
has src/demo/Main.java '.welcome("World"'
example build 1 OK
echo "all guides: $(($(date +%s) - started)) s"

# Its home cannot be deleted while it still writes there.
kill "$ide_pid"
while kill -0 "$ide_pid" 2>/dev/null; do sleep 1; done
