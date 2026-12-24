//! `redvig ide`: runs Kotlin inside a JetBrains IDE, through the redvig plugin
//! (specs/intellij/plugin.md). The plugin only runs JARs that redvig signed;
//! finding the IDE, wrapping the code, and compiling it happen here.

mod download;
mod installed;
mod screen;
mod script;
mod start;
mod wire;

use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::home;
use crate::tools::{Context, Io, number, text, unsupported};
use installed::{Installed, Plugin};

pub const HELP: &str = "\
Usage: ide [list]
       ide install [IDE_PATH]
       ide download [PRODUCT]
       ide start [IDE] [PROJECT]
       ide run [--project PATH|NAME] [--pid PID] [--timeout SECONDS]
               [--allow-dialogs] -e CODE | FILE | -
       ide open [--pid PID] [--timeout SECONDS] DIR
       ide windows [--pid PID] [--timeout SECONDS]
       ide screenshot [--window ID | --project PATH|NAME] [--pid PID]
               [--timeout SECONDS] [FILE]
       ide input --window ID [--pid PID] [--timeout SECONDS] SEQUENCE
  list     the running IDEs with their open projects, and the installed IDEs
  install  put the redvig plugin into the installed IDEs, or into the one at IDE_PATH;
           the IDE loads it at its next start
  download get the current release of an IDE from JetBrains, several gigabytes: only when the
           user wants it. PRODUCT is idea (the default), pycharm, webstorm, goland, rider, clion,
           phpstorm, rubymine, datagrip, rustrover, or dataspell. It takes minutes: if your
           MCP client gives up on long calls, run `redvig ide download` in a shell
  start    start an installed IDE, by product name or path, and open PROJECT in it. The user
           answers the windows of a first start: redvig accepts nothing and changes no settings
  run      compile Kotlin and run it inside the IDE, with all of its API
  open     open a project directory in a running IDE, and wait until it is open, or until
           the IDE asks the user something, such as whether to trust the project
  windows  the visible windows with their IDs, dialogs, indexing, and background tasks
  screenshot  a PNG of a window, and its components with the points to click. Without
           --window: the modal dialog in front, else the project's window
  input    send keys and clicks; for what `run` cannot do, as it depends on the screen.
           Steps, separated by commas or lines; points are those of the screenshot:
           click:Left@120,200  click:CTRL+Right@120,200  press:CTRL+SHIFT+A  press:ENTER
           type:text  delay:500 (ms)  stick:ALT (held until the end)
           It refuses to answer trust, license, and similar questions: ask the user

The code of `run` is the body of a suspend function on a background thread. In scope:
  project                             the open project (--project, or the working directory)
  println printJson printCsv printToon printException progress     output
  readAction { } smartReadAction { } writeAction { }               access to PSI and files
  findFile findPsiFile findProjectFile findProjectPsiFile findProjectFiles(glob)
  projectScope() allScope()           search scopes
  waitForSmartMode() awaitConfiguration() syncDocuments()          waiting
  runInspectionsDirectly(file)        problems by inspection
  applyPatch(diff)                    apply a unified diff, all of it or nothing
  disposable                          disposed when the code ends
Start with import lines if you need any. Already imported: com.intellij.openapi.
{application,command,editor,fileEditor,project,vfs}.*, com.intellij.psi.{,search.,
search.searches.,util.}*, and kotlinx.coroutines.*.
Use withContext(Dispatchers.EDT) { } for UI.
Example:
  ide run -e 'println(readAction { com.intellij.openapi.roots.ProjectRootManager.getInstance(project).contentRoots.toList() })'
A modal dialog blocks the IDE. If one is open, nothing runs; if one opens, the code stops. The output
has its title and text. Only a dialog that the code opened is cancelled: ask the user to answer others.
  --timeout        for the whole command, with compiling; 600 if not given
  --allow-dialogs  run in any case and leave dialogs alone, for code that opens and handles its own;
                   never answer an agreement, license, or trust dialog for the user
Exceptions that the IDE logs meanwhile are printed too; the code may have caused them.
Exit codes: 0 done, 1 it failed, or the code did not compile, threw, or was stopped by a dialog, 2 wrong usage or no IDE.
";

const TIMEOUT: u64 = 600;
const DESCRIBE: &str = "dev.redvig.runtime.Describe";

/// A running IDE with the plugin.
struct Running {
    pid: u64,
    socket: PathBuf,
    /// The port file.
    port: Value,
    projects: Vec<Project>,
    /// What to compile against.
    classpath: Vec<String>,
}

struct Project {
    id: String,
    name: String,
    path: PathBuf,
}

/// The parts of the `intellij` module (specs/distribution/modules.md).
struct Module {
    plugin: PathBuf,
    /// The code that redvig sends along with every request.
    runtime: PathBuf,
}

impl Module {
    fn find() -> Result<Self, String> {
        let plugin = std::env::var_os("REDVIG_MODULE_INTELLIJ").map(PathBuf::from).filter(|p| p.is_file());
        // <module>/redvig/lib/redvig.jar and <module>/redvig-runtime.jar
        let found = plugin.and_then(|plugin| {
            let runtime = plugin.ancestors().nth(3)?.join("redvig-runtime.jar");
            runtime.is_file().then_some(Module { plugin, runtime })
        });
        found.ok_or_else(|| "this redvig has no IDE plugin: install a release from https://redvig.dev".into())
    }

    fn runtime(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.runtime).map_err(|e| format!("{}: {e}", self.runtime.display()))
    }
}

fn string<'a>(v: &'a Value, pointer: &str) -> &'a str {
    v.pointer(pointer).and_then(Value::as_str).unwrap_or_default()
}

impl Running {
    /// Asks the IDE of a port file. `None` for a file that a crashed IDE left behind.
    fn at(file: &Path, runtime: &[u8], deadline: Option<Instant>) -> Option<Result<Self, String>> {
        let port: Value = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
        if port.get("schema").and_then(Value::as_u64) != Some(1) {
            return None;
        }
        let (pid, socket) = (port.get("pid")?.as_u64()?, PathBuf::from(string(&port, "/socket")));
        let request = wire::Request { pid, class: DESCRIBE, jars: &[runtime], arguments: &[("classpath", "")] };
        let events = wire::send(&socket, &request, deadline).ok()?;
        let mut ide = Running { pid, socket, port, projects: vec![], classpath: vec![] };
        for event in events {
            let event = event.ok()?;
            match event.kind.as_str() {
                "project" => {
                    let mut parts = event.text.splitn(3, '\n').map(str::to_string);
                    let mut next = || parts.next().unwrap_or_default();
                    ide.projects.push(Project { id: next(), name: next(), path: next().into() });
                }
                "classpath" => ide.classpath.push(event.text),
                "done" => return Some(Ok(ide)),
                "rejected" | "error" => {
                    let why = event.text.lines().next().unwrap_or_default();
                    return Some(Err(format!("pid {pid}  {}: {why}", ide.title())));
                }
                _ => {}
            }
        }
        None
    }

    fn title(&self) -> String {
        let i = &self.port;
        format!("{} {} ({})", string(i, "/ide/name"), string(i, "/ide/version"), string(i, "/ide/build"))
    }
}

/// The IDEs that answer, and why others with the plugin do not work with this redvig.
fn running(home: &Path, runtime: &[u8], deadline: Option<Instant>) -> (Vec<Running>, Vec<String>) {
    let files = std::fs::read_dir(home.join("ide")).into_iter().flatten().flatten().map(|e| e.path());
    let (mut found, mut failed) = (vec![], vec![]);
    for ide in files.filter(|f| f.extension().is_some_and(|e| e == "json")).filter_map(|f| Running::at(&f, runtime, deadline)) {
        match ide {
            Ok(ide) => found.push(ide),
            Err(why) => failed.push(why),
        }
    }
    found.sort_by_key(|r| r.pid);
    (found, failed)
}

pub fn ide(cx: &Context, args: Vec<OsString>, io: &mut Io) -> Result<i32, String> {
    let user = home::user_home_dir().map_err(|e| e.to_string())?;
    let mut args = args.into_iter();
    let action = args.next().map_or(Ok("list".into()), text)?;
    let rest: Vec<OsString> = args.collect();
    match action.as_str() {
        "list" if rest.is_empty() => list(&user, io),
        "install" if rest.len() < 2 => install(cx, &user, rest.first(), io),
        "download" if rest.len() < 2 => download::download(&user, rest.first(), io),
        "start" if rest.len() < 3 => start::start(cx, &user, &rest, io),
        "run" => run(cx, &user, rest, io),
        "open" => screen::open(cx, &user, rest, io),
        "windows" => screen::windows(cx, &user, rest, io),
        "screenshot" => screen::screenshot(cx, &user, rest, io),
        "input" => screen::input(cx, &user, rest, io),
        "list" | "install" | "download" | "start" => Err("too many arguments; see --help".into()),
        _ => Err(format!("unknown action {action}; see --help")),
    }
}

fn list(user: &Path, io: &mut Io) -> Result<i32, String> {
    let module = Module::find()?;
    let (running, failed) = running(&user.join(home::HOME_DIR), &module.runtime()?, None);
    let none = running.is_empty() && failed.is_empty();
    io.out.line(if none { b"running    no IDE with the redvig plugin" } else { b"running" });
    for ide in &running {
        let plugin = string(&ide.port, "/plugin/version");
        io.out.line(format!("  pid {}  {}, plugin {plugin}", ide.pid, ide.title()).as_bytes());
        for p in &ide.projects {
            io.out.line(format!("    project {}  {}", p.name, p.path.display()).as_bytes());
        }
    }
    for why in &failed {
        io.out.line(format!("  {why}").as_bytes());
    }
    let installed = installed::all(user);
    io.out.line(if installed.is_empty() { b"installed  no JetBrains IDE found; `redvig ide download` gets one" } else { b"installed" });
    for ide in &installed {
        let plugin = match ide.plugin(&module.plugin) {
            _ if !ide.supported => "not supported, needs 2026.1 or later",
            Plugin::Missing => "no plugin, add it with `redvig ide install`",
            Plugin::Current => "plugin up to date",
            Plugin::Other => "plugin of another release, update it with `redvig ide install`",
        };
        io.out.line(format!("  {} {}  {}: {plugin}", ide.name, ide.version, ide.home.display()).as_bytes());
    }
    Ok(0)
}

fn install(cx: &Context, user: &Path, path: Option<&OsString>, io: &mut Io) -> Result<i32, String> {
    let ours = Module::find()?.plugin;
    let targets = match path {
        Some(p) => {
            let p = cx.cwd.join(p);
            let ide = Installed::at(&p, user).ok_or_else(|| format!("no JetBrains IDE at {}", p.display()))?;
            if !ide.supported {
                return Err(format!("{} {} is not supported: the plugin needs 2026.1 or later", ide.name, ide.version));
            }
            vec![ide]
        }
        None => installed::all(user).into_iter().filter(|i| i.supported).collect(),
    };
    if targets.is_empty() {
        return Err("no JetBrains IDE 2026.1 or later found; name its directory: ide install IDE_PATH, or get one: ide download".into());
    }
    let mut code = 0;
    for ide in targets {
        let title = format!("{} {}", ide.name, ide.version);
        if ide.plugin(&ours) == Plugin::Current {
            io.out.line(format!("{title}: already up to date").as_bytes());
            continue;
        }
        match ide.install(&ours) {
            Ok(jar) => {
                io.out.line(format!("{title}: installed {}; restart the IDE to load it", jar.display()).as_bytes());
            }
            Err(e) => {
                // Windows locks the jar of a running IDE.
                let _ = writeln!(io.err, "ide: {title}: {e}; close the IDE and try again");
                code = 1;
            }
        }
    }
    Ok(code)
}

fn value(parser: &mut lexopt::Parser) -> Result<OsString, String> {
    parser.value().map_err(|e| e.to_string())
}

fn run(cx: &Context, user: &Path, args: Vec<OsString>, io: &mut Io) -> Result<i32, String> {
    use lexopt::Arg::{Long, Short, Value as File};
    let (mut code, mut wanted, mut pid, mut timeout) = (None, None, None, TIMEOUT);
    let mut allow_dialogs = false;
    let mut parser = lexopt::Parser::from_args(args);
    while let Some(arg) = parser.next().map_err(|e| e.to_string())? {
        match arg {
            Short('e') if code.is_none() => code = Some(text(value(&mut parser)?)?),
            Long("project") => wanted = Some(text(value(&mut parser)?)?),
            Long("pid") => pid = Some(number::<u64>(value(&mut parser)?)?),
            Long("timeout") => timeout = number(value(&mut parser)?)?,
            Long("allow-dialogs") => allow_dialogs = true,
            File(file) if code.is_none() => {
                code = Some(if file == "-" {
                    let mut all = String::new();
                    let stdin = io.stdin.as_mut().ok_or("there is no input here: pass the code with -e")?;
                    stdin.read_to_string(&mut all).map_err(|e| e.to_string())?;
                    all
                } else {
                    let path = cx.cwd.join(&file);
                    std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?
                });
            }
            other => return Err(unsupported(other)),
        }
    }
    let code = code.ok_or("no code: pass -e CODE, a file, or - for the input")?;
    let deadline = deadline(timeout)?;
    let late = || late(timeout);

    let module = Module::find()?;
    let runtime = module.runtime()?;
    let (mut ides, failed) = running(&user.join(home::HOME_DIR), &runtime, Some(deadline));
    if Instant::now() >= deadline {
        return Err(late());
    }
    ides.retain(|i| pid.is_none_or(|p| p == i.pid));
    if ides.is_empty() && !failed.is_empty() {
        return Err(failed.join("; "));
    }
    let (ide, project) = choose(ides, wanted.as_deref(), &cx.cwd)?;

    let kotlinc = kotlinc(Path::new(string(&ide.port, "/ide/home")), user)?;
    let runtime_path = module.runtime.to_string_lossy();
    let classpath: Vec<&str> = std::iter::once(&*runtime_path).chain(ide.classpath.iter().map(String::as_str)).collect();
    let java = Path::new(string(&ide.port, "/ide/javaHome"));
    let cancel = io.out.cancel.clone();
    let stop = || cancel.cancelled() || Instant::now() >= deadline;
    let jar = match script::compile(&script::wrap(&code), &classpath, &kotlinc, java, &stop) {
        Ok(jar) => jar,
        Err(script::Failure::Code(messages)) => {
            let _ = io.err.write_all(messages.as_bytes());
            return Ok(1);
        }
        Err(script::Failure::Stopped) => return Err(late()),
        Err(script::Failure::Other(e)) => return Err(format!("the Kotlin compiler failed: {e}")),
    };

    let project = project.iter().map(|p| ("project", p.id.as_str()));
    let arguments: Vec<(&str, &str)> = project.chain(allow_dialogs.then_some(("dialogs", "allow"))).collect();
    let request = wire::Request { pid: ide.pid, class: script::CLASS, jars: &[&jar, &runtime], arguments: &arguments };
    if stop() {
        return Err(late());
    }
    let events = wire::send(&ide.socket, &request, Some(deadline)).map_err(|e| format!("{}: {e}", ide.title()))?;
    io.out.cancel.on_cancel(events.closer().map_err(|e| e.to_string())?);
    stream(events, deadline, timeout, io)
}

fn deadline(timeout: u64) -> Result<Instant, String> {
    Instant::now().checked_add(Duration::from_secs(timeout)).ok_or_else(|| "--timeout is too long".into())
}

fn late(timeout: u64) -> String {
    format!("cancelled after {timeout} s, and nothing was run; see --timeout")
}

/// Prints the events of a run, until it ends. A reader that has enough does not end it: the
/// code may be in the middle of a refactoring, and its result is reported in any case.
fn stream(events: impl Iterator<Item = std::io::Result<wire::Event>>, deadline: Instant, timeout: u64, io: &mut Io) -> Result<i32, String> {
    for event in events {
        // The last event may tell how the code ended, also when it comes late.
        let ended = event.as_ref().is_ok_and(|e| matches!(e.kind.as_str(), "done" | "error" | "rejected" | "failed"));
        if !ended && Instant::now() >= deadline {
            let _ = writeln!(io.err, "ide: cancelled after {timeout} s; see --timeout");
            return Ok(1);
        }
        let Ok(event) = event else { break };
        match event.kind.as_str() {
            "output" => {
                io.out.line(event.text.as_bytes());
                io.out.flush();
            }
            "dialog" | "exception" => {
                let _ = writeln!(io.err, "ide: {}", event.text.trim_end());
            }
            "done" => return Ok(0),
            "error" | "rejected" => {
                let _ = writeln!(io.err, "{}", event.text.trim_end());
                return Ok(1);
            }
            // An action of redvig itself could not do its work.
            "failed" => {
                let _ = writeln!(io.err, "ide: {}", event.text);
                return Ok(1);
            }
            // In MCP the answer comes at the end, where progress says nothing.
            "progress" if io.stdin.is_none() => {}
            "progress" | "warning" => {
                let _ = writeln!(io.err, "{}", event.text.trim_end());
            }
            // Heartbeats, and events of a newer plugin.
            _ => {}
        }
    }
    let _ = writeln!(io.err, "ide: the IDE went away while the code ran");
    Ok(1)
}

/// The project named by the user, else the one around the working directory,
/// else the only one. Never a guess between several.
fn choose(mut ides: Vec<Running>, wanted: Option<&str>, cwd: &Path) -> Result<(Running, Option<Project>), String> {
    if ides.is_empty() {
        return Err("no running IDE with the redvig plugin; see `redvig ide` and `redvig ide install`".into());
    }
    let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let mut all: Vec<(usize, Project)> =
        ides.iter_mut().enumerate().flat_map(|(i, ide)| ide.projects.drain(..).map(move |p| (i, p))).collect();
    let open: String = all.iter().map(|(i, p)| format!("\n  pid {} {} {}", ides[*i].pid, p.name, p.path.display())).collect();
    match wanted {
        Some(w) => {
            let path = real(&cwd.join(w));
            all.retain(|(_, p)| p.name == w || p.id == w || real(&p.path) == path);
        }
        None if all.len() > 1 => {
            let cwd = real(cwd);
            all.retain(|(_, p)| cwd.starts_with(real(&p.path)));
            // Of nested projects, the innermost.
            let depth = |p: &Project| real(&p.path).components().count();
            let most = all.iter().map(|(_, p)| depth(p)).max().unwrap_or(0);
            all.retain(|(_, p)| depth(p) == most);
        }
        None => {}
    }
    match (all.len(), open.is_empty()) {
        (1, _) => {
            let (i, project) = all.remove(0);
            Ok((ides.swap_remove(i), Some(project)))
        }
        (_, true) if wanted.is_none() && ides.len() == 1 => Ok((ides.remove(0), None)),
        (_, true) => Err("no project is open; choose the IDE with --pid, or open the project".into()),
        (0, _) => Err(format!("no open project matches; choose one with --project. Open:{open}")),
        _ => Err(format!("several open projects match; choose one with --project and --pid. Open:{open}")),
    }
}

/// The compiler that the Kotlin plugin of an IDE bundles: this IDE's, else
/// that of another one. `REDVIG_KOTLINC` names a different one.
fn kotlinc(ide_home: &Path, user: &Path) -> Result<PathBuf, String> {
    let named = std::env::var_os("REDVIG_KOTLINC").filter(|v| !v.is_empty()).map(PathBuf::from);
    let homes = std::iter::once(ide_home.to_path_buf()).chain(installed::all(user).into_iter().map(|i| i.home));
    let mut places: Vec<PathBuf> = homes.map(|h| h.join("plugins/Kotlin/kotlinc")).collect();
    if let Some(dir) = named {
        places = vec![dir];
    }
    places.into_iter().find(|k| k.join("lib/kotlin-preloader.jar").is_file()).ok_or_else(|| {
        "no Kotlin compiler: it comes with IntelliJ IDEA and Android Studio, or set REDVIG_KOTLINC to the directory of a kotlinc".into()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::Out;

    /// The exit code, whether the output was cut, and the errors.
    fn run(events: &[(&str, &str)], limit: usize) -> (i32, bool, String) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let mut io = Io { stdin: None, out: Out::new(&mut out, limit), err: &mut err, images: None };
        let events = events.iter().map(|(kind, text)| Ok(wire::Event { kind: kind.to_string(), text: text.to_string() }));
        let code = stream(events, Instant::now() + Duration::from_secs(60), 60, &mut io).unwrap();
        let cut = io.out.cut;
        (code, cut, String::from_utf8(err).unwrap())
    }

    #[test]
    fn a_cut_output_does_not_hide_how_the_code_ended() {
        let long = ("output", "a line that is too long");
        assert_eq!(run(&[long, long, ("done", "")], 10), (0, true, String::new()));
        assert_eq!(run(&[long, long, ("error", "it failed")], 10), (1, true, "it failed\n".into()));
        let (code, cut, err) = run(&[long, long], 10);
        assert!(code == 1 && cut && err.contains("went away"));
    }
}
