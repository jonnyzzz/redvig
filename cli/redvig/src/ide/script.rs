//! Turns the agent's Kotlin into a JAR that the plugin runs
//! (specs/intellij/plugin.md, § Compiling a script).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

pub const CLASS: &str = "RedvigMain";

/// Imported for every script. Packages only: a missing name would break all
/// scripts in that version of the IDE.
const IMPORTS: &str = "import com.intellij.openapi.application.*; import com.intellij.openapi.project.*; import kotlinx.coroutines.*; ";

/// The code as the body of `RedvigScript.run`. Every line keeps its number, so
/// the compiler's messages point into the agent's code: the head goes on the
/// first line, and the code's own imports move there.
pub fn wrap(code: &str, project: bool) -> String {
    let mut imports = String::from(IMPORTS);
    let mut body = Vec::new();
    let mut top = true;
    for line in code.lines() {
        let t = line.trim();
        if top && t.starts_with("import ") {
            imports.push_str(t.split("//").next().unwrap_or(t).trim_end().trim_end_matches(';'));
            imports.push_str("; ");
            body.push("");
            continue;
        }
        top = top && (t.is_empty() || t.starts_with("//"));
        body.push(line);
    }
    let project = if project { "context.project!!" } else { "context.project" };
    let api = "dev.redvig.intellij.api";
    format!(
        "{imports}class {CLASS} : {api}.RedvigScript {{ override suspend fun run(context: {api}.RedvigContext) {{ \
         with<{api}.RedvigContext, Unit>(context) {{ val project = {project}; {}\n}} }} }}\n",
        body.join("\n")
    )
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
pub fn compile(source: &str, classpath: &[&str], kotlinc: &Path, java_home: &Path) -> Result<Vec<u8>, Failure> {
    let other = |what: &str, e: std::io::Error| Failure::Other(format!("{what}: {e}"));
    let work = Work::new().map_err(|e| other("a temporary directory", e))?;
    let (kt, jar, args) = (work.0.join("Script.kt"), work.0.join("script.jar"), work.0.join("args"));
    fs::write(&kt, source).map_err(|e| other("Script.kt", e))?;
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
    Err(if messages.contains("Script.kt:") { Failure::Code(messages) } else { Failure::Other(messages) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapping_keeps_line_numbers_and_moves_imports() {
        let code = "// find it\nimport a.b.C // why\nimport d.*;\n\nval x = C()\nprintln(\"import \" + x)";
        let wrapped = wrap(code, true);
        let lines: Vec<&str> = wrapped.lines().collect();
        assert!(lines[0].starts_with(IMPORTS));
        assert!(lines[0].contains("import a.b.C; import d.*; class RedvigMain"), "{}", lines[0]);
        assert!(lines[0].ends_with("// find it"));
        assert_eq!(lines[1..6], ["", "", "", "val x = C()", "println(\"import \" + x)"]);
    }

    #[test]
    fn the_project_is_nullable_only_without_one() {
        assert!(wrap("", true).contains("val project = context.project!!;"));
        assert!(wrap("", false).contains("val project = context.project;"));
    }
}
