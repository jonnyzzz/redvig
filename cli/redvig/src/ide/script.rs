//! Turns the agent's Kotlin into a JAR that the plugin runs
//! (specs/intellij/plugin.md, § Compiling a script).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

pub const CLASS: &str = "RedvigMain";

/// Imported for every script. Packages of the platform and names of the Kotlin
/// library only: a missing name would break all scripts in that version of the IDE.
const IMPORTS: &str = "\
import com.intellij.openapi.application.*; import com.intellij.openapi.command.*; import com.intellij.openapi.editor.*; \
import com.intellij.openapi.fileEditor.*; import com.intellij.openapi.project.*; import com.intellij.openapi.vfs.*; \
import com.intellij.psi.*; import com.intellij.psi.search.*; import com.intellij.psi.search.searches.*; import com.intellij.psi.util.*; \
import kotlinx.coroutines.*; import kotlin.time.Duration.Companion.minutes; import kotlin.time.Duration.Companion.seconds; ";

const HEAD: &str = "class RedvigMain : dev.redvig.runtime.RedvigScript() { \
override suspend fun dev.redvig.runtime.ScriptContext.script() { ";

/// The code as the body of `RedvigScript.script`. Every line of it keeps its
/// number, for the compiler's messages and for stack traces: what redvig adds
/// goes on the first line, and behind the code's last import.
pub struct Source {
    text: String,
    /// What was added: the line, the column (both from 1), and the text.
    added: [(usize, usize, String); 2],
}

pub fn wrap(code: &str) -> Source {
    let (imports, body) = code.split_at(imports_end(code));
    let head = if imports.is_empty() || imports.ends_with(';') { HEAD.to_string() } else { format!("; {HEAD}") };
    let last = imports.rsplit('\n').next().unwrap_or("");
    let line = imports.matches('\n').count() + 1;
    Source {
        text: format!("{IMPORTS}{imports}{head}{body}\n}} }}\n"),
        added: [(1, 1, IMPORTS.into()), (line, last.chars().count() + 1, head)],
    }
}

/// Where the imports at the top of the code end. Zero if there are none.
fn imports_end(code: &str) -> usize {
    let mut end = 0;
    let mut rest = code;
    loop {
        rest = rest.trim_start();
        let skip = if rest.starts_with("//") {
            rest.find('\n').unwrap_or(rest.len())
        } else if rest.starts_with("/*") {
            rest.find("*/").map_or(rest.len(), |i| i + 2)
        } else if rest.starts_with("import ") {
            let line = rest.split(['\n', ';']).next().unwrap_or("");
            let import = line.split("//").next().unwrap_or("").trim_end().len();
            let semicolon = usize::from(rest[import..].starts_with(';'));
            end = code.len() - rest.len() + import + semicolon;
            import + semicolon
        } else {
            return end;
        };
        rest = &rest[skip..];
    }
}

/// The compiler's messages about the code as the agent wrote it, without what [`wrap`] added.
/// A message is `Script.kt:LINE:COLUMN: ...`, then that line, then a marker below the place.
fn unwrap(messages: &str, source: &Source) -> String {
    let mut result = String::new();
    let mut lines = messages.lines();
    while let Some(line) = lines.next() {
        let place = line.strip_prefix("Script.kt:").and_then(|rest| {
            let mut parts = rest.splitn(3, ':');
            let (l, c) = (parts.next()?.parse::<usize>().ok()?, parts.next()?.parse::<usize>().ok()?);
            Some((l, c, parts.next()?))
        });
        let added: Vec<_> = place.iter().flat_map(|p| source.added.iter().filter(|a| a.0 == p.0)).collect();
        let Some((number, mut column, message)) = place.filter(|_| !added.is_empty()) else {
            result.push_str(line);
            result.push('\n');
            continue;
        };
        let wrapped = column;
        for (_, at, text) in &added {
            if column >= at + text.len() {
                column -= text.len();
            } else {
                column = column.min(*at);
            }
        }
        result.push_str(&format!("Script.kt:{number}:{column}:{message}\n"));
        // A message may have more lines of its own before the line of code.
        for line in lines.by_ref() {
            if line.starts_with(IMPORTS) || added.iter().any(|a| line.contains(&a.2)) {
                let code = added.iter().fold(line.to_string(), |l, a| l.replacen(&a.2, "", 1));
                result.push_str(&code);
                result.push('\n');
                if let Some(marker) = lines.next() {
                    result.push_str(marker.get(wrapped - column..).unwrap_or(marker));
                    result.push('\n');
                }
                break;
            }
            result.push_str(line);
            result.push('\n');
        }
    }
    result
}

/// A private directory, deleted at the end.
struct Work(PathBuf);

impl Work {
    fn new() -> std::io::Result<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let nanos = std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.subsec_nanos());
        let name = format!("redvig-ide-{}-{}-{nanos}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let dir = std::env::temp_dir().join(name);
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(&dir)?;
        Ok(Work(dir))
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub enum Failure {
    /// The code is wrong: the compiler's messages.
    Code(String),
    Other(String),
}

/// Runs `kotlinc` on the IDE's own Java runtime. Returns the JAR.
pub fn compile(source: &Source, classpath: &[&str], kotlinc: &Path, java_home: &Path) -> Result<Vec<u8>, Failure> {
    let other = |what: &str, e: std::io::Error| Failure::Other(format!("{what}: {e}"));
    let work = Work::new().map_err(|e| other("a temporary directory", e))?;
    let (kt, jar, args) = (work.0.join("Script.kt"), work.0.join("script.jar"), work.0.join("args"));
    fs::write(&kt, &source.text).map_err(|e| other("Script.kt", e))?;
    // An argument file: the classpath is longer than a command line may be.
    let quote = |s: &str| format!("\"{}\"\n", s.replace('\\', "\\\\").replace('"', "\\\""));
    let separator = if cfg!(windows) { ";" } else { ":" };
    let list = [
        "-classpath", &classpath.join(separator), "-jdk-home", &java_home.to_string_lossy(), "-jvm-target", "21",
        "-no-stdlib", "-no-reflect", "-nowarn", "-module-name", "redvig-script", "-d", &jar.to_string_lossy(),
        &kt.to_string_lossy(),
    ];
    fs::write(&args, list.iter().map(|a| quote(a)).collect::<String>()).map_err(|e| other("arguments", e))?;

    let java = java_home.join(if cfg!(windows) { "bin/java.exe" } else { "bin/java" });
    let lib = kotlinc.join("lib");
    let output = Command::new(&java)
        // Short runs: start-up matters more than peak speed.
        .args(["-Xmx2g", "-XX:+UseSerialGC", "-XX:TieredStopAtLevel=1", "-cp"])
        .arg(lib.join("kotlin-preloader.jar"))
        .args(["org.jetbrains.kotlin.preloading.Preloader", "-cp"])
        .arg(lib.join("kotlin-compiler.jar"))
        .arg("org.jetbrains.kotlin.cli.jvm.K2JVMCompiler")
        .arg(format!("@{}", args.display()))
        .stdin(Stdio::null())
        .output()
        .map_err(|e| other(&java.to_string_lossy(), e))?;
    if output.status.success() {
        return fs::read(&jar).map_err(|e| other("the compiled script", e));
    }
    let text = String::from_utf8_lossy(&output.stderr);
    // Messages name the file by its path, or by a file: URL.
    let dir = work.0.to_string_lossy();
    let real = work.0.canonicalize().unwrap_or_default();
    let text = [format!("file://{}", real.display()), format!("file://{dir}"), real.display().to_string(), dir.to_string()]
        .iter()
        .fold(text.into_owned(), |t, d| t.replace(&format!("{d}{}", std::path::MAIN_SEPARATOR), "").replace(&format!("{d}/"), ""));
    let messages: String = text.lines().filter(|l| !l.starts_with("WARNING:")).map(|l| format!("{l}\n")).collect();
    let messages = unwrap(messages.trim_start(), source);
    Err(if messages.contains("Script.kt:") { Failure::Code(messages) } else { Failure::Other(messages) })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The code comes back when what was added is taken out.
    fn check(code: &str, imports: &str) {
        let wrapped = wrap(code);
        assert_eq!(wrapped.text, format!("{IMPORTS}{}{HEAD}{}\n}} }}\n", imports, &code[imports.trim_end_matches("; ").len()..]));
        let line = |s: &str| s.lines().count();
        assert_eq!(line(&wrapped.text), line(code) + 1);
    }

    #[test]
    fn the_class_starts_behind_the_imports() {
        check("println(1)", "");
        check("// no\nval x = \"\"\"\nimport a.B\n\"\"\"", "");
        check("import a.B\nprintln(1)", "import a.B; ");
        check("import a.B; println(B())", "import a.B;");
        check("// find it\n/* import c.D\n*/\nimport a.b.C // why\r\nimport d.* // all\n\nval x = C()", "// find it\n/* import c.D\n*/\nimport a.b.C // why\r\nimport d.*; ");
    }

    #[test]
    fn messages_are_about_the_code_of_the_agent() {
        let one = wrap("val a = 1 + b");
        let shift = IMPORTS.len() + HEAD.len();
        let line = one.text.lines().next().unwrap();
        let messages = format!("Script.kt:1:{}: error: no b\n{line}\n{}^\n", shift + 13, " ".repeat(shift + 12));
        assert_eq!(unwrap(&messages, &one), "Script.kt:1:13: error: no b\nval a = 1 + b\n            ^\n");

        let two = wrap("import a.B\nimport c.D\nfoo()");
        let messages = format!("Script.kt:2:8: error: no c\nimport c.D; {HEAD}\n       ^\nScript.kt:3:1: error: no foo\nfoo()\n^^^\n");
        assert_eq!(unwrap(&messages, &two), "Script.kt:2:8: error: no c\nimport c.D\n       ^\nScript.kt:3:1: error: no foo\nfoo()\n^^^\n");
    }
}
