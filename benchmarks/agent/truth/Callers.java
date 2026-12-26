import com.sun.source.tree.*;
import com.sun.source.util.*;
import java.nio.file.*;
import java.util.*;
import javax.lang.model.element.*;
import javax.tools.*;

/**
 * Calls and method references of a method, resolved by javac.
 * Usage: java Callers.java METHOD PARAMETER_COUNT FILE_WITH_PATHS FILE_WITH_CLASSPATH
 */
class Callers {
    public static void main(String[] a) throws Exception {
        var compiler = ToolProvider.getSystemJavaCompiler();
        var files = compiler.getStandardFileManager(null, null, null);
        int[] errors = {0};
        var task = (JavacTask) compiler.getTask(null, files, d -> {
            if (d.getKind() == Diagnostic.Kind.ERROR && errors[0]++ < 20) System.err.println(d);
        }, List.of("-proc:none", "-Xmaxerrs", "100000", "-cp", Files.readString(Path.of(a[3])).strip()), null,
            files.getJavaFileObjectsFromPaths(Files.readAllLines(Path.of(a[2])).stream().map(Path::of).toList()));
        var units = task.parse();
        task.analyze();
        var trees = Trees.instance(task);
        for (var unit : units) {
            new TreePathScanner<Void, Void>() {
                void check(Tree t, String name) {
                    if (!name.equals(a[0])) return;
                    Element e = trees.getElement(getCurrentPath());
                    long at = trees.getSourcePositions().getEndPosition(unit, t instanceof MethodInvocationTree m ? m.getMethodSelect() : t);
                    String place = unit.getSourceFile().getName() + ":" + unit.getLineMap().getLineNumber(at);
                    if (e instanceof ExecutableElement m)
                        System.out.println(place + "\t" + m.getEnclosingElement() + "\t" + m.getParameters().size()
                            + (m.getParameters().size() == Integer.parseInt(a[1]) ? "\tyes" : "\tno"));
                    else System.out.println(place + "\tUNRESOLVED");
                }
                @Override public Void visitMethodInvocation(MethodInvocationTree t, Void v) {
                    var s = t.getMethodSelect();
                    check(t, s instanceof MemberSelectTree m ? m.getIdentifier().toString() : s.toString());
                    return super.visitMethodInvocation(t, v);
                }
                @Override public Void visitMemberReference(MemberReferenceTree t, Void v) {
                    check(t, t.getName().toString());
                    return super.visitMemberReference(t, v);
                }
            }.scan(unit, null);
        }
        System.err.println(errors[0] + " errors");
    }
}
