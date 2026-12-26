import com.sun.source.tree.*;
import com.sun.source.util.*;
import java.nio.file.*;
import java.util.*;
import javax.tools.*;

/** The named classes of FILES: PATH<TAB>NAME<TAB>KIND<TAB>SUPERTYPES, as Kotlin.kt prints them. Usage: java Types.java FILE_WITH_PATHS */
class Types {
    record Decl(String name, List<String> supers, String place, Tree.Kind kind) {}

    public static void main(String[] a) throws Exception {
        var compiler = ToolProvider.getSystemJavaCompiler();
        var files = compiler.getStandardFileManager(null, null, null);
        var task = (JavacTask) compiler.getTask(null, files, d -> System.err.println("not parsed: " + d), List.of("-proc:none", "--enable-preview", "--release", "21"), null,
            files.getJavaFileObjectsFromPaths(Files.readAllLines(Path.of(a[0])).stream().map(Path::of).toList()));
        List<Decl> all = new ArrayList<>();
        for (var unit : task.parse()) {
            new TreePathScanner<Void, Void>() {
                @Override public Void visitClass(ClassTree c, Void v) {
                    List<String> supers = new ArrayList<>();
                    if (c.getExtendsClause() != null) supers.add(simple(c.getExtendsClause()));
                    c.getImplementsClause().forEach(t -> supers.add(simple(t)));
                    if (!c.getSimpleName().isEmpty())
                        all.add(new Decl(c.getSimpleName().toString(), supers, unit.getSourceFile().getName(), c.getKind()));
                    return super.visitClass(c, v);
                }
            }.scan(unit, null);
        }
        for (var d : all) System.out.println(d.place + "\t" + d.name + "\t" + d.kind + "\t" + String.join(",", d.supers));
    }

    static String simple(Tree t) {
        if (t instanceof ParameterizedTypeTree p) return simple(p.getType());
        String s = t.toString();
        return s.substring(s.lastIndexOf('.') + 1);
    }
}
