//! `redvig ide windows`, `screenshot`, `input`, and `open`: actions that ship
//! compiled in redvig-runtime.jar (specs/intellij/plugin.md, § Windows,
//! screenshots, input, and opening projects).

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

use super::{Module, Project, Running, TIMEOUT, choose, running, stream, value, wire};
use crate::home;
use crate::sshsig::base64;
use crate::tools::{Context, Io, number, text, unsupported};

/// Providers refuse a larger image, and with it the whole conversation.
const MAX_MCP_IMAGE: usize = 5_000_000;

#[derive(Default)]
struct Options {
    pid: Option<u64>,
    project: Option<String>,
    window: Option<String>,
    timeout: Option<u64>,
    /// The one positional argument.
    rest: Option<OsString>,
}

/// `known` are the options of the action.
fn options(args: Vec<OsString>, known: &[&str]) -> Result<Options, String> {
    use lexopt::Arg::{Long, Value};
    let mut o = Options::default();
    let mut parser = lexopt::Parser::from_args(args);
    while let Some(arg) = parser.next().map_err(|e| e.to_string())? {
        match arg {
            Long("pid") => o.pid = Some(number(value(&mut parser)?)?),
            Long("project") if known.contains(&"project") => o.project = Some(text(value(&mut parser)?)?),
            Long("window") if known.contains(&"window") => o.window = Some(text(value(&mut parser)?)?),
            Long("timeout") if known.contains(&"timeout") => o.timeout = Some(number(value(&mut parser)?)?),
            Value(v) if o.rest.is_none() && known.contains(&"") => o.rest = Some(v),
            other => return Err(unsupported(other)),
        }
    }
    Ok(o)
}

/// The running IDEs, or the one with `pid`. Never empty.
fn ides(user: &Path, runtime: &[u8], pid: Option<u64>) -> Result<Vec<Running>, String> {
    let (mut ides, failed) = running(&user.join(home::HOME_DIR), runtime);
    ides.retain(|i| pid.is_none_or(|p| p == i.pid));
    if ides.is_empty() && !failed.is_empty() {
        return Err(failed.join("; "));
    }
    if ides.is_empty() {
        return Err("no running IDE with the redvig plugin; see `redvig ide` and `redvig ide install`".into());
    }
    Ok(ides)
}

fn send(ide: &Running, runtime: &[u8], class: &str, arguments: &[(&str, &str)], io: &mut Io) -> Result<wire::Events, String> {
    let class = format!("dev.redvig.runtime.{class}");
    let request = wire::Request { pid: ide.pid, class: &class, jars: &[runtime], arguments };
    let events = wire::send(&ide.socket, &request).map_err(|e| format!("{}: {e}", ide.title()))?;
    io.out.cancel.on_cancel(events.closer().map_err(|e| e.to_string())?);
    Ok(events)
}

fn deadline(timeout: u64) -> Instant {
    Instant::now() + Duration::from_secs(timeout)
}

/// The IDE with the window. An ID names a window without its project, so the
/// project only chooses between several IDEs.
fn target(cx: &Context, ides: Vec<Running>, o: &Options) -> Result<(Running, Option<Project>), String> {
    let mut ides = ides;
    if o.window.is_some() && o.project.is_none() && ides.len() == 1 {
        return Ok((ides.remove(0), None));
    }
    choose(ides, o.project.as_deref(), &cx.cwd)
}

pub fn windows(_: &Context, user: &Path, args: Vec<OsString>, io: &mut Io) -> Result<i32, String> {
    let o = options(args, &[])?;
    let runtime = Module::find()?.runtime()?;
    let mut code = 0;
    for ide in ides(user, &runtime, o.pid)? {
        io.out.line(format!("pid {}  {}", ide.pid, ide.title()).as_bytes());
        let events = send(&ide, &runtime, "ListWindows", &[], io)?;
        code = code.max(stream(events, deadline(TIMEOUT), TIMEOUT, io)?);
    }
    Ok(code)
}

pub fn screenshot(cx: &Context, user: &Path, args: Vec<OsString>, io: &mut Io) -> Result<i32, String> {
    let o = options(args, &["window", "project", ""])?;
    let runtime = Module::find()?.runtime()?;
    let (ide, project) = target(cx, ides(user, &runtime, o.pid)?, &o)?;
    let mut arguments: Vec<(&str, &str)> = project.iter().map(|p| ("project", p.id.as_str())).collect();
    arguments.extend(o.window.iter().map(|w| ("window", w.as_str())));

    let mut image = None;
    let events = send(&ide, &runtime, "TakeScreenshot", &arguments, io)?.filter_map(|event| match event {
        Ok(e) if e.kind == "image" => {
            image = Some(e.text);
            None
        }
        other => Some(other),
    });
    let code = stream(events, deadline(TIMEOUT), TIMEOUT, io)?;
    let Some(image) = image else { return Ok(code.max(1)) };
    deliver(image, o.rest.map(|f| cx.cwd.join(f)), io)?;
    Ok(code)
}

/// Puts the image into the answer, or into a file whose path it prints.
fn deliver(image: String, file: Option<PathBuf>, io: &mut Io) -> Result<(), String> {
    let fits = image.len() <= MAX_MCP_IMAGE;
    if file.is_some() || io.images.is_none() || !fits {
        let png = base64(&image)?;
        let path = match file {
            Some(path) => std::fs::write(&path, png).map_err(|e| format!("{}: {e}", path.display())).map(|()| path),
            None => temporary(&png).map_err(|e| format!("a temporary file: {e}")),
        }?;
        io.out.line(format!("image {}", path.display()).as_bytes());
    }
    match &mut io.images {
        Some(images) if fits => images.push(image),
        _ => {}
    }
    Ok(())
}

/// A new file that only the user can read: the screen can show anything.
fn temporary(png: &[u8]) -> std::io::Result<PathBuf> {
    let nanos = UNIX_EPOCH.elapsed().map_or(0, |d| d.as_nanos());
    let path = std::env::temp_dir().join(format!("redvig-screenshot-{nanos}.png"));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&path)?.write_all(png)?;
    Ok(path)
}

pub fn input(cx: &Context, user: &Path, args: Vec<OsString>, io: &mut Io) -> Result<i32, String> {
    let o = options(args, &["window", ""])?;
    let window = o.window.as_deref().ok_or("no --window; `ide windows` and `ide screenshot` print the IDs")?;
    let sequence = text(o.rest.clone().ok_or("no input sequence, such as \"click:Left@120,200, type:hello\"")?)?;
    let runtime = Module::find()?.runtime()?;
    let (ide, _) = target(cx, ides(user, &runtime, o.pid)?, &o)?;
    let events = send(&ide, &runtime, "SendInput", &[("window", window), ("sequence", &sequence)], io)?;
    stream(events, deadline(TIMEOUT), TIMEOUT, io)
}

pub fn open(cx: &Context, user: &Path, args: Vec<OsString>, io: &mut Io) -> Result<i32, String> {
    let o = options(args, &["timeout", ""])?;
    let path = cx.cwd.join(o.rest.ok_or("no directory to open")?);
    if !path.is_dir() {
        return Err(format!("{} is not a directory", path.display()));
    }
    let timeout = o.timeout.unwrap_or(TIMEOUT);
    let runtime = Module::find()?.runtime()?;
    let mut ides = ides(user, &runtime, o.pid)?;
    if ides.len() > 1 {
        // The one that has the project open already, if any.
        let real = |p: &Path| p.canonicalize().ok();
        let has = |i: &Running| i.projects.iter().any(|p| real(&p.path).is_some_and(|r| Some(r) == real(&path)));
        let list: String = ides.iter().map(|i| format!("\n  pid {} {}", i.pid, i.title())).collect();
        ides.retain(has);
        if ides.len() != 1 {
            return Err(format!("several IDEs run; choose one with --pid:{list}"));
        }
    }
    let path = path.to_str().ok_or("the path is not UTF-8")?;
    let events = send(&ides[0], &runtime, "OpenProject", &[("path", path)], io)?;
    stream(events, deadline(timeout), timeout, io)
}
