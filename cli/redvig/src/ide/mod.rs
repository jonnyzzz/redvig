//! `redvig ide`: runs Kotlin inside a JetBrains IDE, through the redvig plugin
//! (specs/intellij/plugin.md). The plugin only offers the API; finding the
//! IDE, wrapping the code, and compiling it happen here.

mod http;
mod installed;
mod script;

use std::ffi::OsString;
use std::io::{BufRead, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::home;
use crate::tools::{Context, Io, number, text, unsupported};
use installed::{Installed, Plugin};

pub const HELP: &str = "\
Usage: ide [list]
       ide install [IDE_PATH]
       ide run [--project PATH|NAME] [--pid PID] [--timeout SECONDS] -e CODE | FILE | -
  list     the running IDEs with their open projects, and the installed IDEs
  install  put the redvig plugin into the installed IDEs, or into the one at IDE_PATH;
           the IDE loads it at its next start
  run      compile Kotlin and run it inside the IDE, with all of its API

The code is the body of a suspend function on a background thread. In scope:
  project         the open project (chosen by --project, or by the working directory)
  println(value)  prints to the output of this command
Start with import lines if you need any; com.intellij.openapi.application.*,
com.intellij.openapi.project.*, and kotlinx.coroutines.* are already imported.
Read the project model and PSI inside readAction { }, change them inside
writeCommandAction or writeAction { }, and use withContext(Dispatchers.EDT) { } for UI.
Example:
  ide run -e 'println(readAction { com.intellij.openapi.roots.ProjectRootManager.getInstance(project).contentRoots.toList() })'
Exit codes: 0 done, 1 the code did not compile or threw, 2 nothing was run.
";

/// The plugin sends a heartbeat every 10 s: longer silence means it is gone.
const SILENCE: Duration = Duration::from_secs(45);
const TIMEOUT: u64 = 600;

/// A running IDE that answers.
struct Running {
    pid: u64,
    url: String,
    token: String,
    /// The answer of `GET /ide`.
    info: Value,
}

struct Project {
    id: String,
    name: String,
    path: PathBuf,
}

fn string<'a>(v: &'a Value, pointer: &str) -> &'a str {
    v.pointer(pointer).and_then(Value::as_str).unwrap_or_default()
}

impl Running {
    /// From a port file. `None` for a file that a crashed IDE left behind.
    fn at(file: &Path) -> Option<Self> {
        let port: Value = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
        if port.get("schema").and_then(Value::as_u64) != Some(1) {
            return None;
        }
        let (url, token) = (string(&port, "/url").to_string(), string(&port, "/token").to_string());
        let mut answer = http::request(&url, &token, "GET", "/ide", b"", SILENCE).ok().filter(|r| r.status == 200)?;
        let mut body = Vec::new();
        answer.body.read_to_end(&mut body).ok()?;
        Some(Running { pid: port.get("pid")?.as_u64()?, url, token, info: serde_json::from_slice(&body).ok()? })
    }

    fn title(&self) -> String {
        let i = &self.info;
        format!("{} {} ({})", string(i, "/ide/name"), string(i, "/ide/version"), string(i, "/ide/build"))
    }

    fn projects(&self) -> Vec<Project> {
        let list = self.info.get("projects").and_then(Value::as_array).into_iter().flatten();
        list.map(|p| Project {
            id: string(p, "/id").into(),
            name: string(p, "/name").into(),
            path: string(p, "/path").into(),
        })
        .collect()
    }
}

fn running(home: &Path) -> Vec<Running> {
    let files = std::fs::read_dir(home.join("ide")).into_iter().flatten().flatten().map(|e| e.path());
    let mut found: Vec<Running> =
        files.filter(|f| f.extension().is_some_and(|e| e == "json")).filter_map(|f| Running::at(&f)).collect();
    found.sort_by_key(|r| r.pid);
    found
}

/// The plugin's jar of this release, from the launcher (specs/distribution/modules.md).
fn plugin_jar() -> Option<PathBuf> {
    std::env::var_os("REDVIG_MODULE_INTELLIJ").map(PathBuf::from).filter(|p| p.is_file())
}

pub fn ide(cx: &Context, args: Vec<OsString>, io: &mut Io) -> Result<i32, String> {
    let user = home::user_home_dir().map_err(|e| e.to_string())?;
    let mut args = args.into_iter();
    let action = args.next().map_or(Ok("list".into()), text)?;
    let rest: Vec<OsString> = args.collect();
    match action.as_str() {
        "list" if rest.is_empty() => list(&user, io),
        "install" if rest.len() < 2 => install(cx, &user, rest.first(), io),
        "run" => run(cx, &user, rest, io),
        "list" | "install" => Err("too many arguments; see --help".into()),
        _ => Err(format!("unknown action {action}; see --help")),
    }
}

fn list(user: &Path, io: &mut Io) -> Result<i32, String> {
    let running = running(&user.join(home::HOME_DIR));
    io.out.line(if running.is_empty() { b"running    no IDE with the redvig plugin" } else { b"running" });
    for ide in &running {
        let plugin = string(&ide.info, "/plugin/version");
        io.out.line(format!("  pid {}  {}, plugin {plugin}", ide.pid, ide.title()).as_bytes());
        for p in ide.projects() {
            io.out.line(format!("    project {}  {}", p.name, p.path.display()).as_bytes());
        }
    }
    let ours = plugin_jar();
    let installed = installed::all(user);
    io.out.line(if installed.is_empty() { b"installed  no JetBrains IDE found" } else { b"installed" });
    for ide in &installed {
        let plugin = match ide.plugin(ours.as_deref()) {
            _ if !ide.supported => "not supported, needs 2026.1 or later",
            Plugin::Missing => "no plugin, add it with `redvig ide install`",
            Plugin::Current => "plugin up to date",
            Plugin::Other if ours.is_some() => "plugin of another release, update it with `redvig ide install`",
            Plugin::Other => "plugin installed",
        };
        io.out.line(format!("  {} {}  {}: {plugin}", ide.name, ide.version, ide.home.display()).as_bytes());
    }
    Ok(0)
}

fn install(cx: &Context, user: &Path, path: Option<&OsString>, io: &mut Io) -> Result<i32, String> {
    let ours = plugin_jar().ok_or("this redvig has no plugin: install a release from https://redvig.dev")?;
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
        return Err("no JetBrains IDE 2026.1 or later found; name its directory: ide install IDE_PATH".into());
    }
    let mut code = 0;
    for ide in targets {
        let title = format!("{} {}", ide.name, ide.version);
        if ide.plugin(Some(&ours)) == Plugin::Current {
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
    let mut parser = lexopt::Parser::from_args(args);
    while let Some(arg) = parser.next().map_err(|e| e.to_string())? {
        match arg {
            Short('e') if code.is_none() => code = Some(text(value(&mut parser)?)?),
            Long("project") => wanted = Some(text(value(&mut parser)?)?),
            Long("pid") => pid = Some(number::<u64>(value(&mut parser)?)?),
            Long("timeout") => timeout = number(value(&mut parser)?)?,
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
    let deadline = Instant::now() + Duration::from_secs(timeout);

    let mut ides = running(&user.join(home::HOME_DIR));
    ides.retain(|i| pid.is_none_or(|p| p == i.pid));
    let (ide, project) = choose(ides, wanted.as_deref(), &cx.cwd)?;

    let ide_home = Path::new(string(&ide.info, "/ide/home"));
    let kotlinc = kotlinc(ide_home, user)?;
    let classpath = ide.info.get("classpath").and_then(Value::as_array).into_iter().flatten();
    let classpath: Vec<&str> = classpath.filter_map(Value::as_str).collect();
    let source = script::wrap(&code, project.is_some());
    let java = Path::new(string(&ide.info, "/ide/javaHome"));
    let jar = match script::compile(&source, &classpath, &kotlinc, java) {
        Ok(jar) => jar,
        Err(script::Failure::Code(messages)) => {
            let _ = io.err.write_all(messages.as_bytes());
            return Ok(1);
        }
        Err(script::Failure::Other(e)) => return Err(format!("the Kotlin compiler failed: {e}")),
    };

    let mut path = format!("/execute?class={}", script::CLASS);
    if let Some(p) = &project {
        path.push_str("&project=");
        path.extend(p.id.bytes().map(|b| if b.is_ascii_alphanumeric() { char::from(b).to_string() } else { format!("%{b:02X}") }));
    }
    let answer = http::request(&ide.url, &ide.token, "POST", &path, &jar, SILENCE);
    let mut answer = answer.map_err(|e| format!("{}: {e}", ide.title()))?;
    if answer.status != 200 {
        let mut why = String::new();
        let _ = answer.body.read_to_string(&mut why);
        return Err(format!("{}: {} {why}", ide.title(), answer.status));
    }
    stream(answer.body, deadline, timeout, io)
}

/// Prints the events of a run. Returning early closes the connection, and the
/// plugin then cancels the code.
fn stream(mut events: Box<dyn BufRead>, deadline: Instant, timeout: u64, io: &mut Io) -> Result<i32, String> {
    let mut line = String::new();
    loop {
        line.clear();
        if Instant::now() >= deadline {
            let _ = writeln!(io.err, "ide: cancelled after {timeout} s; see --timeout");
            return Ok(1);
        }
        if !matches!(events.read_line(&mut line), Ok(n) if n > 0) {
            let _ = writeln!(io.err, "ide: the IDE went away while the code ran");
            return Ok(1);
        }
        let event: Value = serde_json::from_str(&line).map_err(|e| format!("the plugin's answer: {e}"))?;
        match string(&event, "/type") {
            "output" => {
                if !io.out.line(string(&event, "/text").as_bytes()) {
                    // The reader has enough. In MCP that is a cut output, which the answer says.
                    return Ok(0);
                }
                io.out.flush();
            }
            "done" => return Ok(0),
            "error" => {
                let trace = string(&event, "/stacktrace");
                let shown = if trace.is_empty() { string(&event, "/message") } else { trace };
                let _ = writeln!(io.err, "{}", shown.trim_end());
                return Ok(1);
            }
            // Heartbeats, and events of a newer plugin.
            _ => {}
        }
    }
}

/// The project named by the user, else the one around the working directory,
/// else the only one. Never a guess between several.
fn choose(ides: Vec<Running>, wanted: Option<&str>, cwd: &Path) -> Result<(Running, Option<Project>), String> {
    if ides.is_empty() {
        return Err("no running IDE with the redvig plugin; see `redvig ide` and `redvig ide install`".into());
    }
    let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let mut all: Vec<(usize, Project)> =
        ides.iter().enumerate().flat_map(|(i, ide)| ide.projects().into_iter().map(move |p| (i, p))).collect();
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
    let mut ides = ides;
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
