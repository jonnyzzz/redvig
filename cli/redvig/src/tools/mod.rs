//! The search and viewing commands (specs/cli/search.md). The CLI and the MCP
//! server run the same functions with the same arguments, so an agent that
//! knows `rg` or `grep` knows both. All of them only read, except `ide`.

pub mod brief;
mod code;
mod describe;
mod engine;
mod find;
mod names;
mod posix;
mod rest;
mod search;
mod symbols;
mod tree;
mod view;

pub use rest::is_test;
pub use tree::real_path;

use std::collections::HashMap;
use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::cancel::Cancel;
use crate::ide;
use crate::index::{self, Index, Snapshot, git_root, manifest};
use crate::symbols::table::Table;

/// What a command can use: exits with a code, or with a usage error.
type Run = fn(&Context, Vec<OsString>, &mut Io) -> Result<i32, String>;

pub struct Tool {
    pub name: &'static str,
    /// One line for the usage text.
    pub summary: &'static str,
    /// The options, for `--help`.
    pub help: &'static str,
    /// The MCP description. Without one, the tool is not in the list of the MCP server: a client sends that list to the
    /// model with each request, and an agent has these commands in its shell.
    pub brief: Option<&'static str>,
    run: Run,
}

pub const TOOLS: &[Tool] = &[
    Tool { name: "rg", summary: "search file contents, as ripgrep, from the index", help: search::RG_HELP, brief: Some(brief::RG), run: search::rg },
    Tool { name: "grep", summary: "search file contents, as grep, from the index", help: search::GREP_HELP, brief: None, run: search::grep },
    Tool { name: "find", summary: "find files and directories", help: find::HELP, brief: None, run: find::find },
    Tool { name: "ls", summary: "list a directory", help: view::LS_HELP, brief: None, run: view::ls },
    Tool { name: "cat", summary: "print files", help: view::CAT_HELP, brief: None, run: view::cat },
    Tool { name: "head", summary: "print the start of files", help: view::HEAD_HELP, brief: None, run: view::head },
    Tool { name: "tail", summary: "print the end of files", help: view::TAIL_HELP, brief: None, run: view::tail },
    Tool { name: "sed", summary: "print chosen lines of files", help: view::SED_HELP, brief: None, run: view::sed },
    Tool { name: "wc", summary: "count lines, words, and bytes", help: view::WC_HELP, brief: None, run: view::wc },
    Tool { name: "outline", summary: "list the declarations of a source file", help: symbols::OUTLINE_HELP, brief: Some(brief::OUTLINE), run: symbols::outline },
    Tool { name: "symbols", summary: "find declarations by name", help: symbols::SYMBOLS_HELP, brief: Some(brief::SYMBOLS), run: symbols::symbols },
    Tool { name: "def", summary: "find where a name is declared", help: symbols::DEF_HELP, brief: Some(brief::DEF), run: symbols::def },
    Tool { name: "refs", summary: "find the uses of a name", help: symbols::REFS_HELP, brief: Some(brief::REFS), run: symbols::refs },
    Tool { name: "package", summary: "list packages, or the files and imports of one", help: symbols::PACKAGE_HELP, brief: Some(brief::PACKAGE), run: symbols::package },
    Tool { name: "code", summary: "find code by its shape, with placeholders", help: code::HELP, brief: Some(brief::CODE), run: code::code },
    Tool { name: "search", summary: "find code by a description in English", help: describe::HELP, brief: Some(brief::SEARCH), run: describe::search },
    Tool { name: "index", summary: "build, show, or delete the index of a repository", help: INDEX_HELP, brief: None, run: index_command },
    Tool { name: "ide", summary: "run Kotlin inside a running JetBrains IDE", help: ide::HELP, brief: Some(brief::IDE), run: ide::ide },
];

/// Whether an exit code is a failure: for a search, 1 means that nothing matched.
pub fn failed(name: &str, code: i32) -> bool {
    code > 1 || (code == 1 && !matches!(name, "rg" | "grep" | "symbols" | "def" | "refs" | "package" | "code" | "search"))
}

pub fn tool(name: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|t| t.name == name)
}

/// The streams of one call.
pub struct Io<'a> {
    /// `None` where there is no input to read, as in an MCP call.
    pub stdin: Option<&'a mut dyn Read>,
    pub out: Out<'a>,
    pub err: &'a mut dyn Write,
    /// Where an answer can hold images, as in an MCP call: PNG in base64.
    pub images: Option<&'a mut Vec<String>>,
}

/// The output: stops the work when the reader is gone or has enough.
pub struct Out<'a> {
    to: &'a mut dyn Write,
    /// Bytes left before the output is cut.
    left: usize,
    pub cut: bool,
    closed: bool,
    /// Why the output could not be written, unless its reader is just gone.
    pub failed: Option<io::Error>,
    /// Set in an MCP call: the client can cancel it.
    pub cancel: Cancel,
}

impl<'a> Out<'a> {
    pub fn new(to: &'a mut dyn Write, limit: usize) -> Self {
        Out { to, left: limit, cut: false, closed: false, failed: None, cancel: Cancel::default() }
    }

    /// Whether more is wanted.
    pub fn write(&mut self, bytes: &[u8]) -> bool {
        if self.closed || self.cut || self.cancel.cancelled() {
            return false;
        }
        let part = &bytes[..bytes.len().min(self.left)];
        self.cut = part.len() < bytes.len();
        self.left -= part.len();
        let written = self.to.write_all(part);
        self.check(written);
        !self.closed && !self.cut
    }

    /// Shows what a slow command printed so far.
    pub fn flush(&mut self) {
        if !self.closed {
            let flushed = self.to.flush();
            self.check(flushed);
        }
    }

    fn check(&mut self, result: io::Result<()>) {
        if let Err(e) = result {
            self.closed = true;
            // `redvig rg ... | head` ends this way, and that is fine.
            if e.kind() != io::ErrorKind::BrokenPipe {
                self.failed = Some(e);
            }
        }
    }

    pub fn line(&mut self, bytes: &[u8]) -> bool {
        self.write(bytes) && self.write(b"\n")
    }
}

/// Indexes that a long-lived process keeps open.
#[derive(Default)]
pub struct Cache(Mutex<HashMap<PathBuf, Arc<Index>>>);

type Taken = (Vec<u8>, Option<Arc<Snapshot>>);

/// Where a command runs. One per call: it holds the snapshots that
/// it took, so all parts of a command see the same state.
pub struct Context<'a> {
    pub cwd: PathBuf,
    /// `~/.redvig`; `None` reads everything from the disk.
    home: Option<PathBuf>,
    cache: &'a Cache,
    /// Per repository: the directory that was compared with the disk, empty for all, and what came out.
    taken: Mutex<HashMap<PathBuf, Vec<Taken>>>,
}

impl<'a> Context<'a> {
    pub fn new(cwd: &Path, home: Option<PathBuf>, cache: &'a Cache) -> io::Result<Self> {
        Ok(Context { cwd: tree::real_path(cwd)?, home, cache, taken: Mutex::default() })
    }

    fn try_snapshot(&self, home: &Path, root: &Path, within: &[u8]) -> io::Result<Arc<Snapshot>> {
        let cached = self.cache.0.lock().unwrap_or_else(|e| e.into_inner()).get(root).cloned();
        let snapshot = Snapshot::take(home, root, within, cached)?;
        self.cache.0.lock().unwrap_or_else(|e| e.into_inner()).insert(root.to_path_buf(), snapshot.index.clone());
        Ok(Arc::new(snapshot))
    }

    /// The state of a repository, or `None` to read the disk instead. Only what is `within` this directory is
    /// compared with the disk; an empty path means all.
    fn snapshot(&self, root: &Path, within: &[u8]) -> Option<Arc<Snapshot>> {
        let mut taken = self.taken.lock().unwrap_or_else(|e| e.into_inner());
        let taken = taken.entry(root.to_path_buf()).or_default();
        let covers = |dir: &[u8]| dir.is_empty() || within.strip_prefix(dir).is_some_and(|r| r.is_empty() || r[0] == b'/');
        if let Some((_, s)) = taken.iter().find(|t| covers(&t.0)) {
            return s.clone();
        }
        // Without an index the answer is the same, only slower.
        let s = self.home.as_deref().and_then(|home| self.try_snapshot(home, root, within).ok());
        taken.push((within.to_vec(), s.clone()));
        s
    }
}

/// Runs a command. Returns its exit code: 2 for a usage error.
pub fn run(tool: &Tool, cx: &Context, args: Vec<OsString>, io: &mut Io) -> i32 {
    if args.len() == 1 && args[0] == "--help" {
        io.out.write(format!("redvig {} - {}\n\n{}", tool.name, tool.summary, tool.help).as_bytes());
        return 0;
    }
    match (tool.run)(cx, args, io) {
        Ok(code) => code,
        Err(e) => {
            let _ = writeln!(io.err, "{}: {e}", tool.name);
            2
        }
    }
}

/// An error in the words of the standard tools.
fn reason(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::NotFound => "No such file or directory".into(),
        io::ErrorKind::PermissionDenied => "Permission denied".into(),
        io::ErrorKind::IsADirectory => "Is a directory".into(),
        _ => e.to_string(),
    }
}

/// Text of an argument that must be UTF-8.
pub fn text(value: OsString) -> Result<String, String> {
    value.into_string().map_err(|v| format!("not UTF-8: {}", v.to_string_lossy()))
}

pub fn number<T: std::str::FromStr>(value: OsString) -> Result<T, String> {
    let s = text(value)?;
    s.parse().map_err(|_| format!("not a valid number: {s}"))
}

/// The error for an option this command does not have. Options are never
/// ignored: a different answer than the one asked for is worse than none.
pub fn unsupported(arg: lexopt::Arg) -> String {
    let name = match arg {
        lexopt::Arg::Short(c) => format!("-{c}"),
        lexopt::Arg::Long(l) => format!("--{l}"),
        lexopt::Arg::Value(v) => return format!("unexpected argument {}", v.to_string_lossy()),
    };
    format!("option {name} is not supported by redvig; see --help")
}

const INDEX_HELP: &str = "\
Usage: index [status|clear] [PATH]
  (none)  bring the index of the Git repository at PATH up to date
  status  the same, and show what differs from the disk
  clear   delete the index: redvig's copy of the sources in ~/.redvig/index, not your files
Searches build and renew the index themselves; this is never required.
";

fn index_command(cx: &Context, args: Vec<OsString>, io: &mut Io) -> Result<i32, String> {
    let mut args = args.into_iter().peekable();
    let action = args.next_if(|a| a == "status" || a == "clear");
    let path = args.next();
    if let Some(extra) = args.next() {
        return Err(format!("unexpected argument {}", extra.to_string_lossy()));
    }
    let path = tree::real_path(&cx.cwd.join(path.unwrap_or_default())).map_err(|e| reason(&e))?;
    let root = git_root(&path).ok_or_else(|| format!("{} is not in a Git repository", path.display()))?;
    let home = cx.home.as_deref().ok_or("the index is off")?;
    if action.as_deref().is_some_and(|a| a == "clear") {
        // Its files stay mapped, and on Windows undeletable, while it is open here.
        cx.cache.0.lock().unwrap_or_else(|e| e.into_inner()).remove(root);
        let had = index::clear(home, root).map_err(|e| e.to_string())?;
        io.out.line(if had { b"deleted" } else { b"there was no index" });
        return Ok(0);
    }
    let start = std::time::Instant::now();
    let snapshot = cx.try_snapshot(home, root, b"").map_err(|e| e.to_string())?;
    let (m, changes) = (&snapshot.index.manifest, &snapshot.changes);
    let mb = |n: u64| format!("{:.1} MB", n as f64 / 1e6);
    let mut lines = vec![
        format!("repository   {}", root.display()),
        format!("files        {} in {} directories", m.files, m.dirs),
        format!("index        {} chunks in {} shards, {}", m.chunks, m.shards, mb(snapshot.index.disk_size())),
        format!("up to date   checked in {} ms", start.elapsed().as_millis()),
    ];
    if action.is_some() {
        let binary = (0..m.files).filter(|i| m.flags(*i) & manifest::BINARY != 0).count();
        lines.push(format!("binary       {binary} files, kept up to the first NUL byte"));
        lines.push(format!("not stored   {} files, read from the disk", snapshot.index.live.len()));
        let built = crate::symbols::built(&snapshot.index);
        let sum = |f: fn(&Table) -> usize| built.iter().map(f).sum::<usize>();
        let of_shards = format!("{} of {} shards", built.len(), m.shards);
        lines.push(format!("symbols      {of_shards}, {} declarations, {} references", sum(Table::decls), sum(Table::refs)));
        lines.push(format!("differences  {} files, read from the disk", changes.files.len() + changes.added.len()));
    }
    for line in lines {
        io.out.line(line.as_bytes());
    }
    Ok(0)
}
