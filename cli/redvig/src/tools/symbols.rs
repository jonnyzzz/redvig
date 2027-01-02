//! `outline`, `symbols`, `def`, `refs`, and `package` (specs/cli/symbols.md).
//!
//! tree-sitter knows syntax and no types. So `def` gives candidates and says
//! why each one is a candidate, and never that one is the right one.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ffi::OsString;
use std::io::{ErrorKind, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use lexopt::Arg::{Long, Short, Value};
use rayon::prelude::*;

use grep_matcher::Matcher;
use ignore::overrides::{Override, OverrideBuilder};
use super::names::{self, Form, Pattern};
use super::rest::{self, Known, WHAT, is_test, line_start};
use super::{Context, Io, reason, text, tree, unsupported};
use crate::index::manifest::order;
use crate::index::{Look, bytes_path, git_root, path_bytes};
use crate::symbols::extract::{Extractor, Parsed};
use crate::symbols::languages::{self, Imports, LANGUAGES};
use crate::symbols::table::{self, Around, BODY, Kind, LEFT_OUT, NONE, PRIVATE, RefKind, WILDCARD};
use crate::symbols::packages::{Naming, Package, Packages};
use crate::symbols::Symbols;

mod receiver;

pub const OUTLINE_HELP: &str = "\
Usage: outline [--full] FILE[:LINE,...]...
The package and the declarations of source files, nested, each with its lines:
  37-41:   public UserModel getUserById(RealmModel realm, String id)
  FILE:40,95  only the declarations around these lines: the function and its class
  --full      signatures also when there are more than 100 declarations in all;
              without it, those with nothing inside then have only lines and name
Read from the syntax, so a file with errors or unusual macros can lack some.
";
pub const SYMBOLS_HELP: &str = "\
Usage: symbols [OPTIONS] PATTERN... [PATH...]
Declarations whose name matches, in the whole Git repository or below PATH:
  PATH:LINE: KIND QUALIFIED.NAME: SIGNATURE
  -e           PATTERN is a regex, as for rg, and matches a part of the name (this is the default)
  --glob       PATTERN is a glob for the whole name: '*Provider', 'org.keycloak.**.User*'
               * and ? stay in one part, ** goes over dots; with a dot it is for the qualified name
  --camel      PATTERN has the beginnings of words: UsProv finds UserProvider, wUP wake_up_process
  --qualified  match a regex against the qualified name
  -g GLOB      only these files, as in rg: -g '*.java' -g '!gen/'; so does --glob 'GLOB' after PATTERN
  -n           line numbers are always shown
  -i           ignore case
  -k KIND,...  class interface enum record annotation struct union trait type
               method constructor function macro field constant variable module
  -p PACKAGE   in this package or below it, by any name that package takes
  -t LANGUAGE  as for rg, such as java, or ts for .ts and .tsx without .js
";
pub const DEF_HELP: &str = "\
Usage: def NAME... [PATH...] | FILE:LINE:COL | FILE:LINE
Each name has its own answer. Paths after the first name, and -g GLOB for files as in rg, limit all answers.
Where a name is declared, in the whole Git repository. NAME may be qualified: UserProvider.getUserById.
From a place in a file, the candidates are in this order, and each says which it is:
  [same file]  [imported]  [same package]  [wildcard import]  [elsewhere]  [private there]
Names are matched, not types: more than one candidate means that the syntax alone cannot tell. COL counts bytes from 1.
";
pub const REFS_HELP: &str = "\
Usage: refs [OPTIONS] NAME... | FILE:LINE:COL | FILE:LINE [PATH...]
       refs [OPTIONS] -e REGEX | --glob GLOB | --camel WORDS [PATH...]
Uses of a name, in the whole Git repository or below PATH:
  PATH:LINE: KIND in DECLARATION (ITS LINES): SOURCE LINE
  -n           line numbers are always shown
  -k KIND,...  call type inherit import other path; path is a part of the path of an import, a package or a type
               inherit alone also shows the types below: inherit in SUBTYPE through TYPE
  -l           only the names of the files; the sentence about the whole answer goes to stderr
  --no-tests   leave out tests, by the usual names of their directories and files
  -p PACKAGE   uses in this package or below it, by any name that package takes
  -t LANGUAGE  as for rg, such as java, or ts for .ts and .tsx without .js
  -g GLOB      only these files, as in rg: -g '*.java' -g '!gen/'; so does --glob after NAME
  -e, --glob, --camel  all names that match, as for symbols; -i ignores case
Each NAME has its own answer. Existing paths after the first name limit all answers: to where the uses are, not to
where the name is declared.
For one NAME, the other lines that have the word follow: macro, code (such as local variables), not parsed, string,
comment, text. So the answer has each line that rg -w NAME finds, and says so. With -k, the first line also counts
the uses of other kinds.
Names are matched, so another declaration of the same name has its uses here too. When several have it, they are listed,
and [2] at a use is the number of its own. In Java, Shop.open has first the uses that are surely of Shop, then those of a
type above or below it, then those whose type is not known. It leaves out the uses of open that are surely of another
type, and says how many. Else Shop.open is the same as open.
";
pub const PACKAGE_HELP: &str = "\
Usage: package [-t LANGUAGE] [NAME [DIR]]
       package [-t LANGUAGE] [-i] -e REGEX | --glob GLOB
DIR limits the answer to files below that directory.
Without NAME, all packages with their number of source files. With it, the files of the package, and what they
import. With a pattern, the packages that match.
  Java, Kotlin, C#  org.keycloak.models
  Go                the import path, the directory, or the name in the source: several packages can have that one
  Python            a.b, from the directories with an __init__.py, or the directory
  Rust              tokio::sync, from the Cargo.toml and the path, or the directory
  JavaScript        @scope/name/src/shop, from the package.json and the path, or the directory
  C, C++            the directory
In a glob, * stays in one part of the name, and ** does not: 'org.keycloak.**'.
";

/// The bytes of a source line or a signature that are shown.
const MAX_TEXT: usize = 200;
/// Candidates that `def` shows for a place in a file.
const MAX_CANDIDATES: usize = 20;
/// With more uses than this, `refs` does not look for the other lines.
const MAX_KNOWN: usize = 5000;
/// The most lines that `refs` shows of those that are no use.
const MAX_REST: usize = 60;
/// With more uses than this, `refs` does not look for the declaration of each.
const MAX_NUMBERED: usize = 5000;
/// With more uses of its name than this, `refs Type.name` does not look for the type of each.
const MAX_TYPED: usize = 20_000;
/// With more declarations of a name than this, `refs` only counts them.
const MAX_DECLARED: usize = 8;

/// A command that answered, or why it could not.
type Answer<T> = Result<T, String>;

/// The repository of a command, and how its paths are shown.
struct Repository {
    root: PathBuf,
    /// The working directory, relative to the root; `None` outside of it.
    cwd: Option<Vec<u8>>,
}

impl Repository {
    /// The repository around a directory, or that directory alone.
    fn around(cx: &Context, dir: &Path) -> Repository {
        let root = git_root(dir).unwrap_or(dir).to_path_buf();
        let cwd = cx.cwd.strip_prefix(&root).ok().map(path_bytes);
        Repository { root, cwd }
    }

    /// Shows a path as the other commands accept it: from the working directory.
    fn show(&self, path: &[u8]) -> Vec<u8> {
        let Some(cwd) = &self.cwd else { return path_bytes(&self.root.join(bytes_path(path))) };
        if cwd.is_empty() {
            return path.to_vec();
        }
        let dirs: Vec<&[u8]> = cwd.split(|b| *b == b'/').collect();
        let parts: Vec<&[u8]> = path.split(|b| *b == b'/').collect();
        let same = dirs.iter().zip(&parts[..parts.len() - 1]).take_while(|(a, b)| a == b).count();
        let up = std::iter::repeat_n(&b".."[..], dirs.len() - same);
        up.chain(parts[same..].iter().copied()).collect::<Vec<_>>().join(&b'/')
    }

    /// A path argument, relative to the root.
    fn relative(&self, cx: &Context, arg: &OsString) -> Answer<Vec<u8>> {
        let path = tree::real_path(&cx.cwd.join(arg)).and_then(|p| std::fs::metadata(&p).map(|_| p));
        let path = path.map_err(|e| format!("{}: {}", arg.to_string_lossy(), reason(&e)))?;
        path.strip_prefix(&self.root).map(path_bytes).map_err(|_| format!("{} is in another repository", arg.to_string_lossy()))
    }

    /// Asks the symbols. `ask` must not print: a damaged index is built again,
    /// and then it is asked again.
    fn ask<T>(&self, cx: &Context, io: &Io, ask: impl Fn(&Symbols) -> T) -> Answer<(Symbols, T)> {
        self.ask_looking(cx, io, Look::Shown, ask)
    }

    fn ask_looking<T>(&self, cx: &Context, io: &Io, mut look: Look, ask: impl Fn(&Symbols) -> T) -> Answer<(Symbols, T)> {
        let cancel = io.out.cancel.clone();
        let stop = move || cancel.cancelled();
        let git = self.root.join(".git").exists();
        for attempt in 0..3 {
            // What stays damaged is answered from the disk.
            let snapshot = if git && attempt < 2 { cx.snapshot(&self.root, b"", look) } else { None };
            let symbols = match Symbols::open(&self.root, snapshot.as_deref(), &stop) {
                Ok(s) => s,
                Err(e) if e.kind() == ErrorKind::Interrupted => return Err(e.to_string()),
                Err(_) if attempt < 2 => continue,
                Err(e) => return Err(reason(&e)),
            };
            let answer = ask(&symbols);
            if symbols.stale() {
                look = Look::All;
                continue;
            }
            if !symbols.damaged() {
                return Ok((symbols, answer));
            }
            symbols.repair();
        }
        Err("the symbols could not be read".into())
    }
}

/// The filters on files.
#[derive(Default)]
struct Files {
    paths: Vec<Vec<u8>>,
    package: Option<String>,
    language: Option<&'static str>,
    /// The root of the repository, and the globs for paths below the working directory, as `rg -g` takes them.
    globs: Option<(PathBuf, Override)>,
}

impl Files {
    fn set_globs(&mut self, cx: &Context, root: &Path, globs: &[String]) -> Answer<()> {
        if globs.is_empty() {
            return Ok(());
        }
        let mut all = OverrideBuilder::new(tree::real_path(&cx.cwd).unwrap_or_else(|_| cx.cwd.clone()));
        for glob in globs {
            all.add(glob).map_err(|e| e.to_string())?;
        }
        self.globs = Some((root.to_path_buf(), all.build().map_err(|e| e.to_string())?));
        Ok(())
    }

    /// Whether the globs keep the file: as in a walk, a directory that they leave out takes its files with it.
    fn globs_keep(&self, path: &[u8]) -> bool {
        let Some((root, globs)) = &self.globs else { return true };
        let path = root.join(bytes_path(path));
        let mut above = path.ancestors().skip(1).take_while(|d| *d != root.as_path());
        !globs.matched(&path, false).is_ignore() && !above.any(|d| globs.matched(d, true).is_ignore())
    }

    fn set_package(&mut self, name: OsString) -> Answer<()> {
        self.package = Some(text(name)?.trim_end_matches('/').into());
        Ok(())
    }

    fn set_language(&mut self, name: OsString) -> Answer<()> {
        let name = text(name)?;
        self.language = Some(languages::by_name(&name)?);
        Ok(())
    }

    /// Whether files are left out.
    fn narrow(&self) -> bool {
        !self.paths.is_empty() || self.package.is_some() || self.language.is_some() || self.globs.is_some()
    }

    fn keep(&self, symbols: &Symbols, part: usize, file: usize) -> bool {
        if !self.narrow() {
            return true;
        }
        if self.language.is_some() && symbols.parts[part].table.file(file).language.map(|l| LANGUAGES[l].name) != self.language {
            return false;
        }
        if let Some(wanted) = &self.package
            && !symbols.package(part, file).is_some_and(|p| p.is_in(wanted.as_bytes()))
        {
            return false;
        }
        let path = if self.paths.is_empty() && self.globs.is_none() { vec![] } else { symbols.parts[part].path(file) };
        self.includes(&path)
    }

    fn includes(&self, path: &[u8]) -> bool {
        let below = |p: &Vec<u8>| p.is_empty() || path.strip_prefix(&p[..]).is_some_and(|r| matches!(r.first(), None | Some(b'/')));
        (self.paths.is_empty() || self.paths.iter().any(below)) && self.globs_keep(path)
    }
}

/// A line of the answer: a place, and what stands around its text.
struct Hit {
    part: usize,
    file: usize,
    offset: usize,
    /// After the line number.
    label: String,
    /// The declaration around it, from its name to its end: its lines are shown.
    around: Option<(usize, usize)>,
    /// What is shown of the source: a range, or the whole line.
    text: Option<Range<usize>>,
    tag: &'static str,
    /// Shown after all others.
    last: bool,
}

fn show_bytes(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// A piece of source as one short line.
pub fn one_line(bytes: &[u8]) -> String {
    let start = &bytes[..bytes.len().min(MAX_TEXT * 4)];
    let mut out = String::new();
    for word in String::from_utf8_lossy(start).split_whitespace() {
        if out.len() + word.len() > MAX_TEXT {
            out.push_str(" ...");
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

/// The number of a line, from an earlier known one.
pub struct Lines<'a> {
    text: &'a [u8],
    at: usize,
    line: usize,
}

impl<'a> Lines<'a> {
    pub fn new(text: &'a [u8]) -> Self {
        Lines { text, at: 0, line: 1 }
    }
    pub fn at(&mut self, offset: usize) -> usize {
        let offset = offset.min(self.text.len());
        if offset < self.at {
            (self.at, self.line) = (0, 1);
        }
        self.line += self.text[self.at..offset].iter().filter(|b| **b == b'\n').count();
        self.at = offset;
        self.line
    }
    /// The lines of a declaration, `8-13` or `8`.
    fn range(&mut self, text: &[u8], (start, end): (usize, usize)) -> String {
        let first = self.at(start);
        let end = end.min(text.len());
        // A `#define` ends with its newline.
        let last = self.at(end - usize::from(text[..end].ends_with(b"\n")));
        if last > first { format!("{first}-{last}") } else { format!("{first}") }
    }
}

fn line_around(text: &[u8], offset: usize) -> &[u8] {
    let offset = offset.min(text.len());
    let start = text[..offset].iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
    let end = text[offset..].iter().position(|b| *b == b'\n').map_or(text.len(), |i| offset + i);
    &text[start..end]
}

/// Prints hits. Those of one file must follow each other; files are rendered in
/// parallel, a window at a time, so a full output stops the work.
fn print(repo: &Repository, symbols: &Symbols, hits: &[Hit], io: &mut Io) {
    let runs: Vec<&[Hit]> = hits.chunk_by(|a, b| (a.part, a.file, a.last) == (b.part, b.file, b.last)).collect();
    for window in runs.chunks(1024) {
        let render = |run: &&[Hit]| {
            let part = &symbols.parts[run[0].part];
            let (path, text) = (repo.show(&part.path(run[0].file)), part.text(run[0].file));
            let (mut lines, mut out) = (Lines::new(text), Vec::new());
            // Of their own: going back for each hit would count a long file again and again.
            let mut starts = Lines::new(text);
            let mut last: Option<((usize, usize), String)> = None;
            for hit in *run {
                let shown = match &hit.text {
                    Some(r) => one_line(text.get(r.clone()).unwrap_or(&[])),
                    None => one_line(line_around(text, hit.offset)),
                };
                out.extend_from_slice(&path);
                if let Some(around) = hit.around.filter(|a| last.as_ref().is_none_or(|l| l.0 != *a)) {
                    let range = starts.range(text, around);
                    last = Some((around, if range.contains('-') { format!(" ({range})") } else { String::new() }));
                }
                let around = hit.around.and(last.as_ref()).map_or("", |l| &l.1);
                let _ = writeln!(out, ":{}: {}{around}: {shown}{}", lines.at(hit.offset), hit.label, hit.tag);
            }
            out
        };
        for out in window.par_iter().map(render).collect::<Vec<_>>() {
            if !io.out.write(&out) {
                return;
            }
        }
    }
}

/// Puts hits in the order of the paths.
fn sort(symbols: &Symbols, hits: &mut [Hit]) {
    let mut paths: HashMap<(usize, usize), Vec<u8>> = HashMap::new();
    for h in hits.iter() {
        paths.entry((h.part, h.file)).or_insert_with(|| symbols.parts[h.part].path(h.file));
    }
    let mut files: Vec<_> = paths.into_iter().collect();
    files.sort_by(|a, b| order(&a.1, &b.1));
    let place: HashMap<(usize, usize), usize> = files.into_iter().enumerate().map(|(i, f)| (f.0, i)).collect();
    hits.sort_by_key(|h| (h.last, place[&(h.part, h.file)], h.offset));
}

/// Says that nothing was found, and what was not looked at.
fn nothing(symbols: &Symbols, what: &str, io: &mut Io) -> i32 {
    let left_out = symbols.files().filter(|(p, f)| symbols.parts[*p].table.file(*f).flags & LEFT_OUT != 0).count();
    let _ = write!(io.err, "{what}");
    if left_out > 0 {
        let _ = write!(io.err, "; {left_out} files have no symbols (over 2 MB, binary, or unreadable): search them with rg");
    }
    let _ = writeln!(io.err);
    1
}

/// A declaration of the index.
struct Found {
    part: usize,
    file: usize,
    decl: table::DeclRecord,
    /// From the outside in, without the package.
    chain: Vec<String>,
    package: String,
}

impl Found {
    fn new(symbols: &Symbols, part: usize, file: usize, decl: usize) -> Found {
        let p = &symbols.parts[part];
        let d = p.table.decl(decl);
        let record = p.table.file(file);
        let chain = p.chain(&d).into_iter().map(show_bytes).collect();
        Found { part, file, decl: d, chain, package: show_bytes(p.table.package(&record).unwrap_or_default()) }
    }

    fn by_files(&self, symbols: &Symbols) -> bool {
        symbols.parts[self.part].table.file(self.file).language.is_some_and(|l| LANGUAGES[l].imports != Imports::Packages)
    }

    /// With the package, where a language has them.
    fn qualified(&self, symbols: &Symbols) -> String {
        let chain = self.chain.join(".");
        if self.package.is_empty() || self.by_files(symbols) { chain } else { format!("{}.{chain}", self.package) }
    }

    fn hit(&self, symbols: &Symbols, tag: &'static str) -> Hit {
        let d = &self.decl;
        let label = format!("{} {}", d.kind.text(), self.qualified(symbols));
        Hit { part: self.part, file: self.file, offset: d.name_start, label, around: None, text: Some(d.signature.0..d.signature.1), tag, last: false }
    }
}

/// `Shop.open` and `Shop#open`; the `#` of a private `#open` in JavaScript belongs to the name.
fn parts(name: &str) -> Vec<&str> {
    let end = |(i, c): (usize, char)| c == '.' || (c == '#' && i > 0 && !name[..i].ends_with('.'));
    let ends: Vec<usize> = name.char_indices().filter(|c| end(*c)).map(|c| c.0).collect();
    let starts = std::iter::once(0).chain(ends.iter().map(|i| i + 1));
    starts.zip(ends.iter().copied().chain([name.len()])).map(|(a, b)| &name[a..b]).collect()
}

/// All declarations with this name.
fn declarations(symbols: &Symbols, name: &str) -> Vec<Found> {
    // `acme::shop::Till`, as C++ and Rust write it.
    let name = &name.replace("::", ".");
    let wanted = parts(name);
    let last = wanted.last().copied().unwrap_or_default();
    let mut out = Vec::new();
    for (p, part) in symbols.parts.iter().enumerate() {
        let Some(n) = part.table.find(last.as_bytes()) else { continue };
        for decl in part.table.named(n) {
            let file = part.table.file_of(decl);
            if symbols.counts(p, file) {
                let found = Found::new(symbols, p, file, decl);
                let qualified = found.qualified(symbols);
                let all: Vec<&str> = qualified.split('.').collect();
                if all.ends_with(&wanted) {
                    out.push(found);
                }
            }
        }
    }
    out
}

/// What an argument of `def` and `refs` names.
enum Target {
    Name(String),
    Place(Box<Place>),
}

/// A name in a file, as that file is on the disk now.
struct Place {
    path: Vec<u8>,
    language: usize,
    text: Vec<u8>,
    parsed: Arc<Parsed>,
    name: Range<usize>,
    kind: Option<RefKind>,
}

impl Place {
    fn name(&self) -> String {
        show_bytes(&self.text[self.name.clone()])
    }
}

/// Reads one source file.
fn read(cx: &Context, arg: &str) -> Answer<(PathBuf, Vec<u8>)> {
    let path = tree::real_path(&cx.cwd.join(arg)).map_err(|e| format!("{arg}: {}", reason(&e)))?;
    let name = path_bytes(&path);
    if !languages::is_source(&name) {
        let mut known: Vec<_> = LANGUAGES.iter().map(|l| l.name).collect();
        known.dedup();
        return Err(format!("{arg}: not a source file of a known language ({})", known.join(", ")));
    }
    let text = crate::index::read_regular(&path).map_err(|e| format!("{arg}: {}", reason(&e)))?;
    Ok((path, text))
}

/// Reads and parses one file.
fn parse(cx: &Context, arg: &str) -> Answer<(PathBuf, usize, Vec<u8>, Parsed)> {
    let (path, text) = read(cx, arg)?;
    let (language, parsed) = parsed(&path, &text, arg)?;
    Ok((path, language, text, parsed))
}

fn parsed(path: &Path, text: &[u8], arg: &str) -> Answer<(usize, Parsed)> {
    let language = languages::of(&path_bytes(path), text);
    let parsed = language.and_then(|l| Some((l, Extractor::default().parse(l, text)?)));
    parsed.ok_or_else(|| format!("{arg}: too large or too complicated for symbols; use rg and sed"))
}

/// `FILE:LINE[:COL]` where that file exists, else a name.
fn target(cx: &Context, arg: &str) -> Answer<(Repository, Target)> {
    let number = |s: &str| s.parse::<usize>().ok().filter(|n| *n > 0);
    let place = arg.rsplit_once(':').and_then(|(rest, last)| {
        let last = number(last)?;
        match rest.rsplit_once(':').and_then(|(file, line)| Some((file, number(line)?))) {
            Some((file, line)) => Some((file, line, Some(last))),
            None => Some((rest, last, None)),
        }
    });
    let Some((file, line, column)) = place else {
        if arg.is_empty() || arg.replace("::", ".").contains(['/', ':']) {
            return Err(format!("{arg:?} is neither a name nor FILE:LINE:COL"));
        }
        return Ok((Repository::around(cx, &cx.cwd), Target::Name(arg.into())));
    };
    let (path, language, text, parsed) = parse(cx, file)?;
    let starts = std::iter::once(0).chain(text.iter().enumerate().filter(|(_, b)| **b == b'\n').map(|(i, _)| i + 1));
    let start = starts.into_iter().nth(line - 1).ok_or_else(|| format!("{file} has no line {line}"))?;
    let end = start + text[start..].iter().position(|b| *b == b'\n').unwrap_or(text.len() - start);
    let found = match column {
        Some(column) => {
            let length = text[start..end].strip_suffix(b"\r").unwrap_or(&text[start..end]).len();
            if column > length {
                return Err(format!("{arg}: line {line} has {length} bytes"));
            }
            let at = start + column - 1;
            let refs = parsed.refs.iter().map(|r| (&r.name, Some(r.kind)));
            let names = parsed.decls.iter().map(|d| (&d.name, None)).chain(parsed.locals.iter().map(|l| (&l.name, None)));
            names.chain(refs).find(|n| n.0.contains(&at)).map(|(n, k)| (n.clone(), k)).or_else(|| {
                // A use of a local variable is not among the references.
                let word = |b: &u8| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'$' || *b >= 0x80;
                let from = text[start..at.min(end)].iter().rposition(|b| !word(b)).map_or(start, |i| start + i + 1);
                let name = from..from + text[from..end].iter().take_while(|b| word(b)).count();
                let used = |l: &&crate::symbols::extract::Local| l.scope.contains(&at) && text[l.name.clone()] == text[name.clone()];
                (name.contains(&at) && parsed.locals.iter().any(|l| used(&l))).then_some((name, None))
            })
        }
        // As the answers show it: the line of a declaration.
        None => None,
    };
    // Agents count the columns wrong, so the only declaration of a line is meant by any of them that has no name.
    let on_line = || {
        let mut all = parsed.decls.iter().filter(|d| (start..end).contains(&d.name.start));
        let first = all.next().map(|d| (d.name.clone(), None));
        first.filter(|_| column.is_none() || all.next().is_none())
    };
    let (name, kind) = found.or_else(on_line).ok_or_else(|| match column {
        Some(_) => format!("{arg}: no name there"),
        None => format!("{arg}: no declaration on this line; add the column"),
    })?;
    let repo = Repository::around(cx, path.parent().unwrap_or(&path));
    let path = path.strip_prefix(&repo.root).map(path_bytes).unwrap_or_default();
    Ok((repo, Target::Place(Box::new(Place { path, language, text, parsed: Arc::new(parsed), name, kind }))))
}

/// The local variable that a place names, as a line to print.
fn local(repo: &Repository, place: &Place) -> Option<String> {
    let name = &place.text[place.name.clone()];
    let at = place.name.start;
    // The innermost scope is the one that begins last.
    let member = place.parsed.refs.iter().any(|r| r.name == place.name) || place.parsed.decls.iter().any(|d| d.name == place.name);
    let found = place.parsed.locals.iter().filter(|l| l.scope.contains(&at) && &place.text[l.name.clone()] == name);
    let l = found.max_by_key(|l| l.scope.start).filter(|_| !member)?;
    let mut lines = Lines::new(&place.text);
    let (line, last) = (lines.at(l.name.start), lines.at(l.scope.end));
    let source = one_line(line_around(&place.text, l.name.start));
    let (path, name) = (show_bytes(&repo.show(&place.path)), show_bytes(name));
    Some(format!("{path}:{line}: local variable or parameter {name}, used up to line {last}: {source}"))
}

/// How near a candidate is to the place that names it: the smaller the nearer.
const RANKS: [&str; 6] = [" [same file]", " [imported]", " [same package]", " [wildcard import]", " [elsewhere]", " [private there]"];

fn is_header(path: &[u8]) -> bool {
    [&b".h"[..], b".hpp", b".hh", b".hxx", b".h++", b".inl", b".ipp", b".tpp"].iter().any(|e| path.ends_with(e))
}

fn rank(symbols: &Symbols, place: &Place, found: &Found) -> usize {
    let part = &symbols.parts[found.part];
    let path = part.path(found.file);
    if path == place.path {
        return 0;
    }
    let style = LANGUAGES[place.language].imports;
    let text = |r: &Range<usize>| &place.text[r.clone()];
    let imports = place.parsed.imports.iter();
    let dir = place.path.iter().rposition(|b| *b == b'/').map_or(&b""[..], |i| &place.path[..i + 1]);
    let same_dir = path.strip_prefix(dir).is_some_and(|rest| !rest.contains(&b'/'));
    // A header is there to be included, `static` or not. In Go, private is what a package keeps.
    let shared = is_header(&path) || (style == Imports::Directories && same_dir);
    if found.decl.flags & PRIVATE != 0 && !shared {
        return 5;
    }
    if style != Imports::Packages {
        // With a `go.mod`, or in `vendor`, the import path is known.
        let name = (style == Imports::Directories).then(|| symbols.package(found.part, found.file)?.name).flatten();
        if let Some(name) = name {
            let imported = place.parsed.imports.iter().any(|i| text(&i.path) == name);
            return if imported { 1 } else if same_dir { 2 } else { 4 };
        }
        let imported = imports.map(|i| text(&i.path)).any(|import| imports_file(symbols, place, found, import));
        return if imported { 1 } else if same_dir { 2 } else { 4 };
    }
    // The type that stands in its own file, and what an import can name in it.
    let dot = if found.package.is_empty() { "" } else { "." };
    let outer = [found.package.as_bytes(), dot.as_bytes(), found.chain[0].as_bytes()].concat();
    let within = |import: &[u8]| import.strip_prefix(&outer[..]).is_some_and(|r| matches!(r.first(), None | Some(b'.')));
    let (all, single): (Vec<_>, Vec<_>) = imports.partition(|i| i.wildcard);
    let package = place.parsed.package.as_ref().map_or(&b""[..], text);
    // `A.B.C` in C# sees what is in `A.B`.
    let csharp = LANGUAGES[place.language].name == "csharp";
    let around = |name: &[u8], outer: &[u8]| name.strip_prefix(outer).is_some_and(|rest| rest.starts_with(b"."));
    if single.iter().any(|i| within(text(&i.path))) {
        1
    } else if package == found.package.as_bytes() || (csharp && around(package, found.package.as_bytes())) {
        2
    } else if all.iter().any(|i| text(&i.path) == found.package.as_bytes() || within(text(&i.path))) {
        3
    } else {
        4
    }
}

/// Whether an import of the file at this place can mean what the file of `found` declares. Not for Java.
fn imports_file(symbols: &Symbols, place: &Place, found: &Found, import: &[u8]) -> bool {
    let path = symbols.parts[found.part].path(found.file);
    let name = || symbols.package(found.part, found.file).and_then(|p| p.name);
    match LANGUAGES[place.language].naming {
        Naming::Cargo => {
            let (own, root) = rust_module(symbols.package_at(place.language, &place.path).name, &place.path);
            reaches_rust(import, (&own, root), &rust_module(name(), &path).0, &found.chain[0])
        }
        Naming::Npm if symbols.npm(&path).is_some_and(|(name, below)| reaches_npm(import, &name, &below)) => true,
        // With a `go.mod`, or in `vendor`, the import path is known.
        Naming::GoMod if name().is_some() => name().is_some_and(|name| import == name),
        _ => reaches(LANGUAGES[place.language].imports, import, &place.path, &path),
    }
}

/// What the imports of a file say about a name in it.
struct Bound {
    /// The module, or the package.
    from: String,
    /// What the name is called there; `None` when it is the module.
    item: Option<String>,
    /// `item` can be a member of this name, or be in a module of this name: `Shop.open`.
    of: Option<String>,
}

impl Bound {
    fn names(&self, symbols: &Symbols, place: &Place, found: &Found) -> bool {
        let Some(item) = &self.item else { return false };
        let reaches = |from: &str| imports_file(symbols, place, found, from.as_bytes());
        let language = &LANGUAGES[place.language];
        let top = found.chain.len() == 1 && found.decl.kind != Kind::Field;
        if found.chain.last() != Some(item) {
            return false;
        }
        if language.imports == Imports::Packages {
            let is = |from: &str| format!("{}.{}", found.package, found.chain.join(".")) == format!("{from}.{item}");
            // Kotlin: `Shop.Companion.open` is `Shop.open`, and Java finds a function of shop.kt in `ShopKt`.
            let file = self.from.rsplit_once('.').filter(|(_, class)| class.ends_with("Kt"));
            return is(&self.from) || is(self.from.strip_suffix(".Companion").unwrap_or(&self.from)) || file.is_some_and(|(package, _)| is(package));
        }
        let Some(of) = &self.of else {
            // `use Status::Done` names a member of a type.
            let member = language.naming == Naming::Cargo && found.chain.len() == 2 && self.from.ends_with(&format!("::{}", found.chain[0]));
            return if member { reaches(&self.from) } else { top && reaches(&self.from) };
        };
        let separator = separator(language);
        let from = self.from.trim_end_matches('.');
        let module = if from.is_empty() { format!("{}{of}", self.from) } else { format!("{from}{separator}{of}") };
        (found.chain[0] == *of && found.chain.len() > 1 && reaches(&self.from)) || (top && separator != "/" && reaches(&module))
    }
}

/// Between a module and what is in it. In JavaScript, a path is no name.
fn separator(language: &languages::Language) -> &'static str {
    match language.naming {
        Naming::Cargo => "::",
        Naming::Npm | Naming::GoMod => "/",
        _ => ".",
    }
}

/// What the name at a place means by the imports; empty where they say nothing about it.
fn bound(place: &Place) -> Vec<Bound> {
    let language = &LANGUAGES[place.language];
    let text = |r: &Range<usize>| show_bytes(&place.text[r.clone()]);
    let name = &place.name;
    let from = |b: &crate::symbols::extract::Binding| b.from.iter().map(text).collect::<Vec<_>>().join(separator(language));
    let here = |b: &crate::symbols::extract::Binding| Bound { from: from(b), item: b.item.as_ref().map(text), of: None };
    let all = &place.parsed.bindings;
    if let Some(b) = all.iter().find(|b| b.item.as_ref() == Some(name) || (b.name.start <= name.start && name.end <= b.name.end)) {
        return vec![here(b)];
    }
    let dot = if language.naming == Naming::Cargo { "::" } else { "." };
    let before = |end: usize| place.text[..end].trim_ascii_end();
    // The names before it: `a.b` in `a.b.name`.
    let mut start = name.start;
    while let Some(rest) = before(start).strip_suffix(dot.as_bytes()) {
        let rest = rest.trim_ascii_end();
        let word = rest.iter().rev().take_while(|b| b.is_ascii_alphanumeric() || **b == b'_' || **b == b'$' || **b >= 0x80).count();
        if word == 0 {
            return vec![];
        }
        start = rest.len() - word;
    }
    // `go/labels` is `labels`, and so is `go/labels/v2`.
    let called = |b: &crate::symbols::extract::Binding| {
        let name = text(&b.name);
        let mut parts = name.rsplit('/');
        let last = parts.next().unwrap_or_default();
        let version = last.len() > 1 && last.starts_with('v') && last[1..].bytes().all(|b| b.is_ascii_digit());
        parts.next().filter(|_| version).unwrap_or(last).to_string()
    };
    if start == name.start {
        // `f(name=1)` and `{ name: 1 }` name something else.
        let after = place.text[name.end..].trim_ascii_start();
        let key = match language.naming {
            Naming::InitFiles => after.starts_with(b"=") && !after.starts_with(b"=="),
            _ => after.starts_with(b":") && !after.starts_with(b"::"),
        };
        if key && [&b"("[..], b",", b"{"].iter().any(|b| before(start).ends_with(b)) {
            return vec![];
        }
        return all.iter().filter(|b| called(b) == text(name)).map(here).collect();
    }
    if language.imports == Imports::Packages {
        return vec![];
    }
    let chain: String = text(&(start..before(name.start).len() - dot.len())).split_whitespace().collect();
    let local = |l: &crate::symbols::extract::Local| l.scope.contains(&start) && text(&l.name) == chain;
    if place.kind != Some(RefKind::Type) && place.parsed.locals.iter().any(local) {
        return vec![];
    }
    let item = Some(text(name));
    let mut out: Vec<Bound> = all.iter().filter(|b| called(b) == chain).map(|b| Bound { from: from(b), item: item.clone(), of: b.item.as_ref().map(text) }).collect();
    if out.is_empty() && language.naming == Naming::Cargo && ["crate", "self", "super"].contains(&chain.split("::").next().unwrap_or_default()) {
        out.push(Bound { from: chain, item, of: None });
    }
    out
}

/// `use a::b::C` in the module `own`: the module `a::b::C`, or the item `C` of the module `a::b`; `item` is what
/// is looked for in the module `wanted`. The crate is the first `root` names of `own`.
fn reaches_rust(import: &[u8], (own, root): (&[String], usize), wanted: &[String], item: &str) -> bool {
    let text = String::from_utf8_lossy(import);
    let all: Vec<&str> = text.split("::").map(str::trim).collect();
    let is = |base: &[String], names: &[&str]| base.iter().map(String::as_str).chain(names.iter().copied()).eq(wanted.iter().map(String::as_str));
    let below = |base: &[String], names: &[&str]| {
        is(base, names) || names.split_last().is_some_and(|(last, names)| *last == item && is(base, names))
    };
    let ups = all.iter().take_while(|n| **n == "super").count();
    match all[0] {
        "super" => below(&own[..own.len().saturating_sub(ups)], &all[ups..]),
        "self" => below(own, &all[1..]),
        "crate" => below(&own[..root.min(own.len())], &all[1..]),
        // A module below this one, or a crate.
        _ => below(own, &all) || below(&[], &all),
    }
}

/// `@scope/name` is each file of that package, since what it exports are built files, and `@scope/name/lib/shop`
/// is `src/shop.ts` in it.
fn reaches_npm(import: &[u8], name: &str, below: &[u8]) -> bool {
    let Some(rest) = import.strip_prefix(name.as_bytes()) else { return false };
    let Some(wanted) = rest.strip_prefix(b"/") else { return rest.is_empty() };
    fn module(path: &[u8]) -> &[u8] {
        let ends = [".d.ts", ".d.mts", ".d.cts", ".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs"];
        let path = ends.iter().find_map(|e| path.strip_suffix(e.as_bytes())).unwrap_or(path);
        let path = path.strip_suffix(b"/index").unwrap_or(path);
        ["src/", "lib/", "dist/", "build/", "es/", "esm/", "cjs/"].iter().find_map(|d| path.strip_prefix(d.as_bytes())).unwrap_or(path)
    }
    module(wanted) == module(below)
}

/// The module of a Rust file, by the names of its crate, or where that is not known by its path. With it, how many of
/// the names are the crate.
fn rust_module(name: Option<Vec<u8>>, path: &[u8]) -> (Vec<String>, usize) {
    if let Some(name) = name {
        return (String::from_utf8_lossy(&name).split("::").map(String::from).collect(), 1);
    }
    let path = String::from_utf8_lossy(path.strip_suffix(b".rs").unwrap_or(path)).into_owned();
    let mut parts: Vec<String> = path.split('/').map(String::from).collect();
    parts.pop_if(|p| ["mod", "lib", "main"].contains(&p.as_str()));
    let root = parts.iter().rposition(|n| n == "src").map_or(1, |i| i + 1);
    (parts, root)
}

/// Whether an import, as it is written in the file `from`, can mean the file `path`.
/// Where the build looks for what is not relative is not known, so then the end of a path counts.
fn reaches(style: Imports, import: &[u8], from: &[u8], path: &[u8]) -> bool {
    let dir = &from[..from.iter().rposition(|b| *b == b'/').map_or(0, |i| i + 1)];
    let ends = |long: &[u8], short: &[u8]| {
        !short.is_empty() && long.strip_suffix(short).is_some_and(|rest| rest.is_empty() || rest.ends_with(b"/"))
    };
    let below = |rest: &[u8]| normal(&[dir, rest].concat());
    match style {
        Imports::Packages => false,
        Imports::Files => {
            let name = import.get(1..import.len().saturating_sub(1)).unwrap_or(b"");
            path == below(name) || ends(path, name)
        }
        // `example.org/module/pkg/shop` is `pkg/shop`, and also `vendor/example.org/module/pkg/shop`.
        Imports::Directories => {
            let of = path.iter().rposition(|b| *b == b'/').map_or(&b""[..], |i| &path[..i]);
            // Without a domain it is of the standard library, such as `errors`, or of a module with a short name.
            let domain = import.split(|b| *b == b'/').next().is_some_and(|first| first.contains(&b'.'));
            of == import || (domain && ends(of, import)) || ends(import, of)
        }
        Imports::Modules => {
            let file = path.iter().rposition(|b| *b == b'.').map_or(path, |i| &path[..i]);
            // TypeScript imports `./shop.js`, which is made from `shop.ts`; `shop.d.ts` tells the types of a module.
            let typed = [&b".ts"[..], b".tsx", b".mts", b".cts"].iter().any(|e| path.ends_with(e));
            let file = file.strip_suffix(b".d").filter(|_| typed).unwrap_or(file);
            let made = [&b".js"[..], b".jsx", b".mjs", b".cjs"].iter().find_map(|e| import.strip_suffix(*e));
            let import = made.filter(|_| typed).unwrap_or(import);
            let module = [&b"/index"[..], b"/__init__"].iter().find_map(|i| file.strip_suffix(*i)).unwrap_or(file);
            if import.starts_with(b"./") || import.starts_with(b"../") || import == b"." || import == b".." {
                let wanted = below(import);
                return wanted == path || wanted == module || wanted == file;
            }
            // `.model` and `..store.db` in Python; `lib/shop.js` and `shop.model`.
            let dots = import.iter().take_while(|b| **b == b'.').count();
            if dots > 0 {
                let rest: Vec<u8> = import[dots..].iter().map(|b| if *b == b'.' { b'/' } else { *b }).collect();
                return below(&[b"../".repeat(dots - 1), rest].concat()) == module;
            }
            if path.ends_with(b".py") || path.ends_with(b".pyi") {
                let wanted: Vec<u8> = import.iter().map(|b| if *b == b'.' { b'/' } else { *b }).collect();
                // `import os` is nearly never some `os.py`: one name alone is a file beside this one, or at a root.
                let alone = !wanted.contains(&b'/');
                return if alone { module == below(&wanted) || module == wanted || ends(module, &[b"src/", &wanted[..]].concat()) } else { ends(module, &wanted) };
            }
            // A name alone is a package from elsewhere.
            import.contains(&b'/') && (ends(module, import) || ends(path, import))
        }
    }
}

/// Resolves `a/../b` in a path of an include.
fn normal(path: &[u8]) -> Vec<u8> {
    let mut out: Vec<&[u8]> = Vec::new();
    for part in path.split(|b| *b == b'/') {
        match part {
            b"." | b"" => {}
            b".." => drop(out.pop()),
            p => out.push(p),
        }
    }
    out.join(&b'/')
}

/// Whether a name in C# is that of an attribute, as in `[Old]` and `[Test, property: Acme.Old]`.
fn in_attribute(text: &[u8], name: usize) -> bool {
    let word = |b: &u8| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'.' || *b >= 0x80;
    let path = text[..name].iter().rev().take_while(|b| word(b)).count();
    matches!(text[..name - path].trim_ascii_end().last(), Some(b'[' | b',' | b':'))
}

/// The candidates for a place, the nearest first. With them, what an import says about the name and no candidate fits.
fn candidates(symbols: &Symbols, place: &Place, bound: &[Bound]) -> (Vec<(usize, Found)>, bool) {
    // `real` in `import { real as nick }`, and what this file itself calls `nick`.
    let real = bound.iter().find_map(|b| b.item.clone()).unwrap_or_else(|| place.name());
    let mut found = declarations(symbols, &real);
    if LANGUAGES[place.language].name == "csharp" && in_attribute(&place.text, place.name.start) {
        found.extend(declarations(symbols, &format!("{real}Attribute")));
    }
    if real != place.name() {
        found.extend(declarations(symbols, &place.name()).into_iter().filter(|f| symbols.parts[f.part].path(f.file) == place.path));
    }
    found.retain(|f| symbols.parts[f.part].table.file(f.file).language.is_some_and(|l| LANGUAGES[l].goes_with(&LANGUAGES[place.language])));
    let mut all: Vec<(usize, Found)> = found.into_iter().map(|f| (rank(symbols, place, &f), f)).collect();
    let named: Vec<bool> = all.iter().map(|(_, f)| bound.iter().any(|b| b.names(symbols, place, f))).collect();
    // An import of a type says nothing about where its members are.
    let decides = named.contains(&true) || bound.iter().any(|b| b.of.is_none());
    if decides {
        for ((rank, _), named) in all.iter_mut().zip(&named) {
            match (*rank, named) {
                (0, _) => {}
                (_, true) => *rank = 1,
                (1 | 3, false) => *rank = 4,
                _ => {}
            }
        }
        // `from m import close` cannot name a method.
        if bound.iter().all(|b| b.of.is_none()) && matches!(LANGUAGES[place.language].imports, Imports::Modules) && LANGUAGES[place.language].naming != Naming::Cargo {
            all.retain(|(rank, f)| *rank <= 1 || f.chain.len() == 1);
        }
    }
    let contradicted = decides && !bound.is_empty() && !all.iter().any(|c| c.0 <= 1);
    // In C, `a->f` and `a.f` are fields, and `f` is none. In C++, `f` can be one of `this`.
    let cpp = LANGUAGES[place.language].name == "cpp";
    if LANGUAGES[place.language].imports == Imports::Files && place.kind.is_some_and(|k| k != RefKind::Type) {
        let before = place.text[..place.name.start].trim_ascii_end();
        let member = before.ends_with(b"->") || before.ends_with(b".");
        let fits = |f: &Found| (cpp && !member) || matches!(f.decl.kind, Kind::Field | Kind::Method) == member;
        if all.iter().any(|c| fits(&c.1)) {
            all.retain(|c| fits(&c.1));
        }
    }
    // The kind of the use narrows them, unless that leaves nothing.
    // In Go, `new(name)` takes a type or a value.
    let name = place.text[..place.name.start].trim_ascii_end();
    let call = name.iter().rposition(|b| !b.is_ascii_alphanumeric() && *b != b'_' && *b != b'.').map_or(&b""[..], |i| &name[..=i]);
    let doubt = LANGUAGES[place.language].name == "go" && call.ends_with(b"new(");
    let fits: fn(Kind) -> bool = match place.kind.filter(|_| !doubt) {
        Some(RefKind::Call) => |k| k.is_callable() || k.is_type() || k == Kind::Field,
        Some(RefKind::Type | RefKind::Inherit) => Kind::is_type,
        _ => |_| true,
    };
    if all.iter().any(|c| fits(c.1.decl.kind)) {
        all.retain(|c| fits(c.1.decl.kind));
    }
    // An included header declares a function that another file defines.
    let function = |f: &Found| if cpp { f.decl.kind.is_callable() } else { f.decl.kind == Kind::Function };
    let bare = |f: &Found| function(f) && (cpp || f.decl.parent.is_none()) && f.decl.flags & BODY == 0;
    if LANGUAGES[place.language].imports == Imports::Files && all.iter().any(|(r, f)| *r == 1 && bare(f)) {
        all.iter_mut().filter(|(r, f)| matches!(r, 2 | 4) && function(f) && !bare(f)).for_each(|c| c.0 = 1);
    }
    let path = |f: &Found| symbols.parts[f.part].path(f.file);
    all.sort_by(|(a, f), (b, g)| {
        (a, bare(f)).cmp(&(b, bare(g))).then_with(|| order(&path(f), &path(g))).then(f.decl.name_start.cmp(&g.decl.name_start))
    });
    // `cache.New`, or what is imported by name, before a `New` of this file.
    all.sort_by_key(|(_, f)| !bound.iter().any(|b| b.names(symbols, place, f)));
    (all, contradicted)
}

/// After the first name, an existing path limits all the answers.
fn split_args(cx: &Context, args: Vec<OsString>) -> Answer<(Vec<String>, Vec<OsString>)> {
    let (mut names, mut paths) = (Vec::new(), Vec::new());
    for arg in args {
        let path = cx.cwd.join(&arg);
        if !names.is_empty() && path.exists() {
            paths.push(arg);
        } else if !names.is_empty() && arg.to_string_lossy().contains(['/', '*']) && !arg.to_string_lossy().contains(':') {
            // A path with a mistake must not look like a name without uses.
            return Err(format!("{}: No such file or directory", arg.to_string_lossy()));
        } else {
            names.push(text(arg)?);
        }
    }
    if names.is_empty() {
        return Err("a NAME or FILE:LINE:COL is missing".into());
    }
    Ok((names, paths))
}

fn each_name(names: Vec<String>, mut ask: impl FnMut(String) -> Answer<i32>) -> Answer<i32> {
    let mut status = 1;
    for name in names {
        if ask(name)? == 0 {
            status = 0;
        }
    }
    Ok(status)
}

pub fn def(cx: &Context, args: Vec<OsString>, io: &mut Io) -> Result<i32, String> {
    let mut parser = lexopt::Parser::from_args(args);
    let (mut args, mut globs) = (Vec::new(), Vec::new());
    while let Some(a) = parser.next().map_err(|e| e.to_string())? {
        match a {
            Short('g') | Long("glob") => globs.push(text(value(&mut parser)?)?),
            Value(v) => args.push(v),
            other => return Err(unsupported(other)),
        }
    }
    if args.is_empty() && !globs.is_empty() {
        return Err("a NAME is missing; symbols --glob GLOB finds declarations by a pattern".into());
    }
    let (names, paths) = split_args(cx, args)?;
    each_name(names, |name| definition(cx, io, &name, &paths, &globs))
}

fn definition(cx: &Context, io: &mut Io, arg: &str, paths: &[OsString], globs: &[String]) -> Answer<i32> {
    let (repo, target) = target(cx, arg)?;
    let paths = paths.iter().map(|p| repo.relative(cx, p)).collect::<Answer<_>>()?;
    let mut files = Files { paths, ..Files::default() };
    files.set_globs(cx, &repo.root, globs)?;
    let keep = |symbols: &Symbols, f: &Found| files.keep(symbols, f.part, f.file);
    let place = match &target {
        Target::Place(p) => Some(p),
        Target::Name(_) => None,
    };
    if let Some(p) = place
        && files.includes(&p.path)
        && let Some(line) = local(&repo, p)
    {
        io.out.line(line.as_bytes());
        return Ok(0);
    }
    let bound = place.map_or_else(Vec::new, |p| bound(p));
    let contradicted = std::cell::Cell::new(false);
    let (symbols, hits) = repo.ask(cx, io, |symbols| match &target {
        Target::Name(name) => {
            let mut found = declarations(symbols, name);
            // The kernel calls it `sys_openat` and declares it as `SYSCALL_DEFINE4(openat, …`.
            let call = ["__x64_sys_", "__arm64_sys_", "compat_sys_", "sys_"].iter().find_map(|p| name.strip_prefix(p));
            if let Some(call) = call {
                let defined = |f: &Found| {
                    let text = symbols.parts[f.part].text(f.file);
                    let line = &text[line_start(text, f.decl.name_start)..];
                    line.starts_with(b"SYSCALL_DEFINE") || line.starts_with(b"COMPAT_SYSCALL_DEFINE")
                };
                found.extend(declarations(symbols, call).into_iter().filter(defined));
            }
            found.retain(|f| keep(symbols, f));
            // Definitions before the prototypes of the same function, and fields last: many structures have a `read`.
            found.sort_by_cached_key(|f| {
                let path = symbols.parts[f.part].path(f.file).into_iter().map(|b| if b == b'/' { 0 } else { u16::from(b) + 1 });
                let class = match f.decl.kind {
                    Kind::Field => 2,
                    Kind::Function if f.decl.flags & BODY == 0 => 1,
                    _ => 0,
                };
                (class, path.collect::<Vec<_>>(), f.decl.name_start)
            });
            found.iter().map(|f| f.hit(symbols, "")).collect::<Vec<_>>()
        }
        Target::Place(place) => {
            let (all, against) = candidates(symbols, place, &bound);
            contradicted.set(against);
            all.iter().filter(|(_, f)| keep(symbols, f)).map(|(r, f)| f.hit(symbols, RANKS[*r])).collect()
        }
    })?;
    let here = place.map_or_else(|| arg_name(&target), |p| p.name());
    let name = bound.iter().find_map(|b| b.item.clone()).unwrap_or_else(|| here.clone());
    if hits.is_empty() {
        // The member can be declared in another type, such as a parent.
        let last = name.rsplit(['.', ':']).next().unwrap_or_default();
        let others = if last == name { 0 } else { declarations(&symbols, last).len() };
        let more = if others == 0 { String::new() } else { format!("; {others} of {last}: ask for that name alone") };
        return Ok(nothing(&symbols, &format!("def: no declaration of {name} in {}{more}", repo.root.display()), io));
    }
    let shown = if place.is_some() { hits.len().min(MAX_CANDIDATES) } else { hits.len() };
    let order = if place.is_some() && hits.len() > 1 { ", the nearest first" } else { "" };
    let plural = if hits.len() == 1 { "" } else { "s" };
    let alias = if name == here { String::new() } else { format!(", which is {here} here") };
    let head = match bound.first().filter(|_| contradicted.get()) {
        Some(b) if b.item.is_none() => format!("{here} is the import {}; {} declaration{plural} elsewhere by this name", b.from, hits.len()),
        Some(b) => format!("no declaration of {name} found in {}, which is imported here; {} other{plural} by this name", b.from, hits.len()),
        None => format!("{} candidate{plural} by the name {name}{alias}{order}", hits.len()),
    };
    io.out.line(head.as_bytes());
    print(&repo, &symbols, &hits[..shown], io);
    if shown < hits.len() {
        io.out.line(format!("{} more: def {name}", hits.len() - shown).as_bytes());
    }
    Ok(0)
}

/// The types below the types that inherit from a name: `extends UserCache` below `UserCache implements UserProvider`.
/// `first` has the declarations that inherit from it directly.
fn below(symbols: &Symbols, name: &str, first: Vec<(usize, usize)>) -> Vec<Hit> {
    let mut hits = Vec::new();
    let mut seen: HashSet<(usize, usize)> = first.iter().copied().collect();
    let mut asked: HashSet<Vec<u8>> = HashSet::from([name.as_bytes().to_vec()]);
    let mut next = first;
    while !next.is_empty() {
        let mut names: Vec<Vec<u8>> = Vec::new();
        for (p, d) in std::mem::take(&mut next) {
            let table = &symbols.parts[p].table;
            let name = table.name(table.decl(d).name as usize).to_vec();
            if asked.insert(name.clone()) {
                names.push(name);
            }
        }
        for name in names {
            let shown = show_bytes(&name);
            let types = declarations(symbols, &shown).iter().filter(|f| f.decl.kind.is_type()).count();
            let several = if types > 1 { format!(" ({types} types have this name)") } else { String::new() };
            for (p, part) in symbols.parts.iter().enumerate() {
                for r in part.table.find(&name).into_iter().flat_map(|n| part.table.refs_to(n)).filter(|r| r.kind == RefKind::Inherit) {
                    let Around::Decl(d) = r.around else { continue };
                    let file = part.table.file_of(d);
                    if !symbols.counts(p, file) || !seen.insert((p, d)) {
                        continue;
                    }
                    let decl = part.table.decl(d);
                    let within = part.chain(&decl).into_iter().map(show_bytes).collect::<Vec<_>>().join(".");
                    let label = format!("inherit in {within} through {shown}{several}");
                    hits.push(Hit { part: p, file, offset: r.start, label, around: Some((decl.name_start, decl.end)), text: None, tag: "", last: false });
                    next.push((p, d));
                }
            }
        }
    }
    hits
}

fn arg_name(target: &Target) -> String {
    match target {
        Target::Name(n) => n.clone(),
        Target::Place(p) => p.name(),
    }
}

fn value(parser: &mut lexopt::Parser) -> Answer<OsString> {
    parser.value().map_err(|e| e.to_string())
}

/// A list of kinds, as in `-k call,type`.
fn kinds<K: Copy>(value: OsString, all: &[K], name: fn(K) -> &'static str) -> Answer<Vec<K>> {
    // In Go and Rust, a method is a `func` or a `fn` too.
    let value = text(value)?;
    let value = value.split(',').map(|k| if matches!(k.trim(), "func" | "fn") { "function,method" } else { k }).collect::<Vec<_>>().join(",");
    let one = |k: &str| {
        let k = match k.trim() {
            "implement" | "implements" | "extend" | "extends" => "inherit",
            "calls" => "call",
            k => k,
        };
        let known = || all.iter().map(|k| name(*k)).collect::<Vec<_>>().join(", ");
        all.iter().copied().find(|a| name(*a) == k).ok_or_else(|| format!("unknown kind {k}: use {}", known()))
    };
    value.split(',').map(one).collect()
}

/// The names that a pattern finds, each as its table and its number there.
fn names<'a>(symbols: &'a Symbols, pattern: &'a Pattern) -> impl ParallelIterator<Item = (usize, usize)> + 'a {
    let runs = symbols.parts.par_iter().enumerate().flat_map_iter(|(p, part)| part.table.runs().into_iter().map(move |r| (p, r)));
    runs.flat_map_iter(|(p, r)| symbols.parts[p].table.matching(r, &pattern.name).into_iter().map(move |n| (p, n)))
}

/// What `refs` looks for.
enum Names {
    One(String),
    All(Pattern),
}

pub fn refs(cx: &Context, args: Vec<OsString>, io: &mut Io) -> Result<i32, String> {
    let mut parser = lexopt::Parser::from_args(args);
    let (mut args, mut wanted, mut files) = (Vec::new(), Vec::new(), Files::default());
    let (mut form, mut ignore_case, mut no_tests, mut names_only) = (None, false, false, false);
    let mut globs = Vec::new();
    while let Some(a) = parser.next().map_err(|e| e.to_string())? {
        match a {
            Long("no-tests") => no_tests = true,
            Short('l') | Long("files-with-matches") => names_only = true,
            Short('e') | Long("regex") => form = Some(Form::Regex),
            Short('n') => {}
            // Before the name, --glob says what the name is, as for symbols. Else it is for files, as -g and as in rg.
            Long("glob") if args.is_empty() && form.is_none() => form = Some(Form::Glob),
            Short('g') | Long("glob") => globs.push(text(value(&mut parser)?)?),
            Long("camel") => form = Some(Form::Camel),
            Short('i') | Long("ignore-case") => ignore_case = true,
            Short('k') | Long("kind") => wanted = kinds(value(&mut parser)?, RefKind::ALL, RefKind::text)?,
            Short('p') | Long("package") => files.set_package(value(&mut parser)?)?,
            Short('t') | Long("type") => files.set_language(value(&mut parser)?)?,
            Value(v) => args.push(v),
            other => return Err(unsupported(other)),
        }
    }
    if args.is_empty() {
        return Err("a NAME or FILE:LINE:COL is missing".into());
    }
    let (names, paths) = if form.is_some() {
        (vec![text(args.remove(0))?], args)
    } else {
        split_args(cx, args)?
    };
    // `routing Source.java:98` is one question: the place says which one of this name is meant.
    let places: Vec<String> = if names.len() > 1 {
        let place = |n: &String| match n.contains(':').then(|| target(cx, n)) {
            Some(Ok((_, Target::Place(p)))) => Some(p.name()),
            _ => None,
        };
        names.iter().filter_map(place).collect()
    } else {
        vec![]
    };
    let names: Vec<String> = names.into_iter().filter(|n| !places.contains(n)).collect();
    each_name(names, |arg| {
        let mut asked = None;
        let (repo, names) = if let Some(form) = form {
            let pattern = Pattern::new(arg, form, false, ignore_case)?;
            if pattern.qualified.is_some() {
                return Err(last_alone(&pattern.text));
            }
            (Repository::around(cx, &cx.cwd), Names::All(pattern))
        } else {
            if ignore_case {
                return Err("-i needs --regex or --glob".into());
            }
            let (repo, target) = target(cx, &arg)?;
            if let Target::Place(p) = &target
                && let Some(line) = local(&repo, p)
            {
                io.out.line(line.as_bytes());
                return Ok(0);
            }
            let name = match &target {
                Target::Place(p) => member(p).unwrap_or_else(|| p.name()),
                Target::Name(n) => n.clone(),
            };
            // A use shows no package and no type, so a qualified name is asked for by its last part.
            let dotted = name.replace("::", ".");
            match parts(&dotted)[..] {
                [_] => (repo, Names::One(name)),
                [.., ""] => return Err(format!("{name}: a name is missing after the last separator")),
                [.., last] => {
                    let last = last.to_string();
                    asked = Some(name);
                    (repo, Names::One(last))
                }
                [] => return Err("a NAME is missing".into()),
            }
        };
        files.paths = paths.iter().map(|p| repo.relative(cx, p)).collect::<Answer<_>>()?;
        files.set_globs(cx, &repo.root, &globs)?;
        uses(cx, io, &repo, (names, asked), &files, &wanted, (no_tests, names_only))
    })
}

/// The full name of a member of a type of Java, at its declaration. Then the answer is about this one.
fn member(place: &Place) -> Option<String> {
    let all = &place.parsed.decls;
    let mut d = all.iter().find(|d| d.name == place.name).filter(|d| LANGUAGES[place.language].name == "java" && !d.kind.is_type() && d.kind != Kind::Constructor)?;
    let mut chain = vec![show_bytes(&place.text[d.name.clone()])];
    while let Some(up) = all.get(d.parent as usize) {
        d = up;
        chain.push(show_bytes(&place.text[d.name.clone()]));
    }
    chain.extend(place.parsed.package.clone().map(|p| show_bytes(&place.text[p])));
    chain.reverse();
    (chain.len() > 1).then(|| chain.join("."))
}

/// Agents give the file that declares a name, to say which one they mean. But a path says where the uses are.
fn declared_there(symbols: &Symbols, asked: &str, name: &str, files: &Files) -> String {
    let found = declarations(symbols, asked).into_iter().find(|f| files.keep(symbols, f.part, f.file));
    let Some(found) = found else { return String::new() };
    let java = symbols.parts[found.part].table.file(found.file).language.is_some_and(|l| LANGUAGES[l].name == "java");
    match &found.chain[..] {
        [.., of, _] if java && !found.decl.kind.is_type() => format!("; {name} is declared there, and refs {}.{name} without the path has its uses", of),
        _ => format!("; {name} is declared there, and refs {name} without the path has its uses"),
    }
}

/// `-l`: the files with a use, or with a line that can be one, such as in a macro. What is no file name goes to stderr.
fn print_files(repo: &Repository, symbols: &Symbols, hits: &[Hit], others: &[rest::Rest], head: &str, io: &mut Io) -> i32 {
    let _ = writeln!(io.err, "refs: {head}");
    let can_be = others.iter().filter(|r| r.what < rest::NO_CODE && r.line > 0).map(|r| r.path.clone());
    let files: BTreeSet<Vec<u8>> = hits.iter().map(|h| symbols.parts[h.part].path(h.file)).chain(can_be).collect();
    for path in &files {
        io.out.line(&repo.show(path));
    }
    i32::from(files.is_empty())
}

fn last_alone(name: &str) -> String {
    format!("{name}: a use has no package or type that the syntax shows; give the last name alone")
}

#[derive(Default)]
struct LeftOut {
    tests: usize,
    kinds: [usize; RefKind::ALL.len()],
}

impl LeftOut {
    fn summary(&self) -> String {
        let mut text = String::new();
        if self.tests > 0 {
            text += &format!("; {} in tests left out", self.tests);
        }
        let total: usize = self.kinds.iter().sum();
        if total > 0 {
            let uses = if total == 1 { "use of another kind" } else { "uses of other kinds" };
            let each = RefKind::ALL.iter().zip(self.kinds).filter(|(_, n)| *n > 0);
            let kinds = each.map(|(k, n)| format!("{n} {}", k.text())).collect::<Vec<_>>();
            text += &format!("; {total} {uses} left out ({})", kinds.join(", "));
        }
        text
    }
}

/// What a use of `name` has to do with the `Type.name` that was asked for.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Fit {
    Sure,
    /// Of a type above or below: at run time it can be the same method.
    Related,
    Unknown,
    /// Of another type.
    Other,
}

/// What the answer for the last part of the qualified name `asked` has, before the answer itself.
fn by_last(asked: &str, last: &str, (same, all): (usize, usize), (unrelated, above): (usize, bool)) -> String {
    if unrelated > 0 {
        let calls = if unrelated == 1 { "1 use" } else { &format!("{unrelated} uses") };
        let asked = if above { &format!("{asked}, which a type above declares") } else { asked };
        return format!("{asked}: {calls} of {last} left out, of types that are neither above nor below it (refs {last} has them)");
    }
    let head = format!("{asked}: these are the uses of the name {last}");
    match all.saturating_sub(same) {
        _ if above => format!("{head}; a type above declares {asked}"),
        _ if same == 0 => format!("{head}; no declaration here is {asked}"),
        0 => head,
        1 => format!("{head}, which 1 other declaration has too"),
        n => format!("{head}, which {n} other declarations have too"),
    }
}

/// `asked` is the qualified name, when the name is only its last part.
fn uses(cx: &Context, io: &mut Io, repo: &Repository, (wanted_names, asked): (Names, Option<String>), files: &Files, wanted: &[RefKind], (no_tests, names_only): (bool, bool)) -> Answer<i32> {
    let (symbols, (hits, used, (declared, unfit, prototypes, listed, numbered, (unrelated, above, groups, java)), hidden, left, known)) = repo.ask(cx, io, |symbols| {
        // The references by the names `found` in one table.
        // `[Old]` in C# is a use of `OldAttribute`.
        let short = match &wanted_names {
            Names::One(name) => name.strip_suffix("Attribute").filter(|s| !s.is_empty()),
            Names::All(_) => None,
        };
        let one = |(p, found): (usize, &Vec<usize>)| {
            let part = &symbols.parts[p];
            let mut keep = HashMap::new();
            let mut left = LeftOut::default();
            let mut names: HashMap<usize, String> = HashMap::new();
            let mut hits = Vec::new();
            let short = short.and_then(|s| part.table.find(s.as_bytes()));
            for (n, short) in found.iter().map(|n| (*n, false)).chain(short.map(|n| (n, true))) {
                let name = match &wanted_names {
                    Names::One(_) => String::new(),
                    Names::All(_) => format!(" {}", show_bytes(part.table.name(n))),
                };
                for r in part.table.refs_to(n) {
                    let (file, decl) = match r.around {
                        Around::Decl(d) => (part.table.file_of(d), Some(d)),
                        Around::File(f) => (f, None),
                    };
                    let csharp = || part.table.file(file).language.is_some_and(|l| LANGUAGES[l].name == "csharp");
                    if short && !(r.kind == RefKind::Type && csharp() && symbols.counts(p, file) && in_attribute(part.text(file), r.start)) {
                        continue;
                    }
                    let test = keep.entry(file).or_insert_with(|| {
                        if !symbols.counts(p, file) || !files.keep(symbols, p, file) {
                            return None;
                        }
                        Some(no_tests && is_test(&part.path(file)))
                    });
                    match test {
                        None => continue,
                        Some(true) => {
                            left.tests += 1;
                            continue;
                        }
                        Some(false) => {}
                    }
                    if !wanted.is_empty() && !wanted.contains(&r.kind) {
                        left.kinds[r.kind as usize] += 1;
                        continue;
                    }
                    let within = decl.map(|d| {
                        let name = || part.chain(&part.table.decl(d)).into_iter().map(show_bytes).collect::<Vec<_>>().join(".");
                        names.entry(d).or_insert_with(name).as_str()
                    });
                    let kind = r.kind.text();
                    let label = within.map_or_else(|| format!("{kind}{name}"), |w| format!("{kind}{name} in {w}"));
                    let around = decl.map(|d| part.table.decl(d)).map(|d| (d.name_start, d.end));
                    hits.push(Hit { part: p, file, offset: r.start, label, around, text: None, tag: "", last: r.kind == RefKind::Path });
                }
            }
            (hits, left)
        };
        let mut tables: Vec<Vec<usize>> = vec![Vec::new(); symbols.parts.len()];
        let (mut listed, mut prototypes, mut unfit) = (Vec::new(), 0, 0);
        let declared = match &wanted_names {
            Names::One(name) => {
                tables.iter_mut().zip(&symbols.parts).for_each(|(t, part)| t.extend(part.table.find(name.as_bytes())));
                let mut found = declarations(symbols, name);
                // A type and its constructors are one thing.
                let types: HashSet<_> = found.iter().filter(|f| f.decl.kind.is_type()).map(|f| (f.part, f.file, f.chain.clone())).collect();
                let own = |f: &Found| types.contains(&(f.part, f.file, f.chain[..f.chain.len() - 1].to_vec()));
                found.retain(|f| f.decl.kind != Kind::Constructor || !own(f));
                // And so are a function in C and its prototypes.
                let bodies = found.iter().filter(|f| f.decl.flags & BODY != 0).count();
                let plain = |f: &Found| f.decl.kind == Kind::Function && f.decl.parent.is_none() && f.decl.flags & PRIVATE == 0;
                let c = |f: &Found| symbols.parts[f.part].table.file(f.file).language.is_some_and(|l| LANGUAGES[l].name == "c");
                if found.len() > 1 && bodies == 1 && found.iter().all(plain) && found.iter().all(c) {
                    prototypes = found.len() - 1;
                    found.retain(|f| f.decl.flags & BODY != 0);
                }
                // `-k call` asks for no field, where only a method can be called, and `-k type` for no method.
                let java_or_rust = |f: &Found| symbols.parts[f.part].table.file(f.file).language.is_some_and(|l| matches!(LANGUAGES[l].name, "java" | "rust"));
                let fits = |f: &Found| match wanted {
                    [RefKind::Call] => f.decl.kind != Kind::Field || !java_or_rust(f),
                    [RefKind::Type | RefKind::Inherit, ..] if !wanted.iter().any(|k| !matches!(k, RefKind::Type | RefKind::Inherit)) => !f.decl.kind.is_callable() && f.decl.kind != Kind::Field,
                    _ => true,
                };
                if found.iter().any(&fits) {
                    unfit = found.len();
                    found.retain(&fits);
                    unfit -= found.len();
                }
                // With several, an agent has to know which ones: it asked `def` or grep for them.
                if (2..=MAX_DECLARED).contains(&found.len()) {
                    listed = found.iter().map(|f| f.hit(symbols, "")).collect();
                    sort(symbols, &mut listed);
                    listed.iter_mut().zip(1..).for_each(|(h, i)| h.label.insert_str(0, &format!("declaration [{i}]: ")));
                }
                found.len()
            }
            Names::All(pattern) => {
                names(symbols, pattern).collect::<Vec<_>>().into_iter().for_each(|(p, n)| tables[p].push(n));
                0
            }
        };
        let mut hits = Vec::new();
        let mut left = LeftOut::default();
        for (part, omitted) in tables.par_iter().enumerate().map(one).collect::<Vec<_>>() {
            hits.extend(part);
            left.tests += omitted.tests;
            for (count, n) in left.kinds.iter_mut().zip(omitted.kinds) {
                *count += n;
            }
        }
        if let (Names::One(name), [RefKind::Inherit]) = (&wanted_names, wanted) {
            // A path does not end the way to a type: it only hides what is elsewhere.
            let direct = |(p, t): (usize, &Vec<usize>)| -> Vec<(usize, usize)> {
                let table = &symbols.parts[p].table;
                let inherit = t.iter().flat_map(|n| table.refs_to(*n)).filter(|r| r.kind == RefKind::Inherit);
                let decl = |r: table::RefRecord| match r.around {
                    Around::Decl(d) if symbols.counts(p, table.file_of(d)) => Some((p, d)),
                    _ => None,
                };
                inherit.filter_map(decl).collect()
            };
            let first = tables.iter().enumerate().flat_map(direct).collect();
            for hit in below(symbols, name, first).into_iter().filter(|h| files.keep(symbols, h.part, h.file)) {
                if no_tests && is_test(&symbols.parts[hit.part].path(hit.file)) {
                    left.tests += 1;
                } else {
                    hits.push(hit);
                }
            }
        }
        sort(symbols, &mut hits);
        let types = receiver::Types::new(symbols);
        // `RealmProvider.getRealm` leaves out the calls that are surely of another type.
        let (mut unrelated, mut above, mut fits) = (0, false, Vec::new());
        if let (Names::One(_), Some(asked)) = (&wanted_names, &asked)
            && hits.len() <= MAX_TYPED
        {
            let mut ids: Vec<receiver::Id> = declarations(symbols, asked).iter().map(|f| (f.part, f.file, f.decl.name_start)).collect();
            if ids.is_empty() && let [of @ .., last] = &parts(asked)[..] {
                ids = types.inherited(&of.join("."), last);
                above = !ids.is_empty();
            }
            if !ids.is_empty() && ids.len() < declared + unfit {
                // What is no method can still be the field that was asked for.
                let methods = ids.iter().all(|id| types.is_method(*id));
                let owners: Vec<receiver::Id> = ids.iter().filter_map(|id| types.owner_of(*id)).collect();
                // What a type of the JDK has can be overridden only below it, and what `Object` has, everywhere.
                let last = parts(asked).last().copied().unwrap_or_default();
                let apart = !receiver::OBJECT.contains(&last) && owners.iter().all(|o| types.only_here(*o, last));
                let java = |part: usize, file: usize| symbols.parts[part].table.file(file).language.is_some_and(|l| matches!(LANGUAGES[l].name, "java" | "kotlin"));
                let all_java = ids.iter().all(|id| java(id.0, id.1));
                let fit = |h: &Hit| {
                    // TypeScript calls nothing of Java.
                    if all_java && !java(h.part, h.file) {
                        return Fit::Other;
                    }
                    let found = match types.means(h.part, h.file, h.offset) {
                        receiver::Means::NoMember => return Fit::Other,
                        receiver::Means::NoMethod if methods => return Fit::Other,
                        receiver::Means::Outside => return if apart { Fit::Other } else { Fit::Unknown },
                        receiver::Means::Members(found) => found,
                        receiver::Means::Of(all) if all.iter().all(|t| owners.iter().all(|o| types.related_types(*o, *t) == Some(false))) => return Fit::Other,
                        _ => types.member(h.part, h.file, h.offset).into_iter().collect(),
                    };
                    if found.is_empty() {
                        Fit::Unknown
                    } else if found.iter().all(|id| ids.contains(id)) {
                        Fit::Sure
                    } else if found.iter().all(|id| ids.iter().all(|a| types.related(*a, *id) == Some(false))) && !types.is_below((h.part, h.file, h.offset), &owners) {
                        Fit::Other
                    } else {
                        Fit::Related
                    }
                };
                fits = hits.par_iter().map(fit).collect();
                let mut of = fits.iter();
                hits.retain(|_| of.next() != Some(&Fit::Other));
                let all = fits.len();
                fits.retain(|f| *f != Fit::Other);
                unrelated = all - fits.len();
                // Without one that is sure, or with nothing else, there is nothing to tell apart.
                if fits.iter().all(|f| *f == fits[0]) && fits.first() != Some(&Fit::Sure) {
                    fits.clear();
                }
            }
        }
        let numbered = if !listed.is_empty() && hits.len() <= MAX_NUMBERED { number(symbols, &types, &listed, &mut hits) } else { 0 };
        // The sure ones first, each group in the order of the paths.
        let in_java = |h: &&Hit| symbols.parts[h.part].table.file(h.file).language.is_some_and(|l| LANGUAGES[l].name == "java");
        let java = matches!(wanted_names, Names::One(_)) && asked.is_none() && 2 * hits.iter().filter(in_java).count() > hits.len();
        let mut groups: Vec<(Fit, usize)> = Vec::new();
        if !fits.is_empty() {
            let mut with: Vec<(Fit, Hit)> = fits.into_iter().zip(std::mem::take(&mut hits)).collect();
            with.sort_by_key(|w| w.0);
            groups = with.chunk_by(|a, b| a.0 == b.0).map(|g| (g[0].0, g.len())).collect();
            hits = with.into_iter().map(|w| w.1).collect();
        }
        let known = match &wanted_names {
            Names::One(name) if files.package.is_none() && files.language.is_none() => known(symbols, &tables, name),
            _ => None,
        };
        let used = match &wanted_names {
            Names::One(_) => 1,
            // The second word of a label is the name.
            Names::All(_) => hits.iter().filter_map(|h| h.label.split(' ').nth(1)).collect::<HashSet<_>>().len(),
        };
        // An empty answer must not look like an unused name when a filter made it empty.
        let hidden = if hits.is_empty() && (files.narrow() || !wanted.is_empty() || no_tests) {
            let count = |(p, t): (usize, &Vec<usize>)| -> usize {
                let table = &symbols.parts[p].table;
                let file = |around| match around {
                    Around::Decl(d) => table.file_of(d),
                    Around::File(f) => f,
                };
                t.iter().map(|n| table.refs_to(*n).filter(|r| symbols.counts(p, file(r.around))).count()).sum()
            };
            tables.iter().enumerate().map(count).sum()
        } else {
            0
        };
        (hits, used, (declared, unfit, prototypes, listed, numbered, (unrelated, above, groups, java)), hidden, left, known)
    })?;
    if let (Names::One(last), Some(asked)) = (&wanted_names, &asked) {
        let same = declarations(&symbols, asked).len();
        if same == 0 && declared == 0 && languages::is_source(asked.as_bytes()) {
            return Err(format!("{asked} looks like a file, and no declaration has this name; give a NAME or FILE:LINE:COL"));
        }
        let line = by_last(asked, last, (same, declared + unfit), (unrelated, above));
        if names_only {
            let _ = writeln!(io.err, "refs: {line}");
        } else {
            io.out.line(line.as_bytes());
        }
    }
    let what = match &wanted_names {
        Names::One(name) => name,
        Names::All(pattern) => &pattern.text,
    };
    let below: Vec<OsString> = files.paths.iter().map(|p| repo.root.join(bytes_path(p)).into()).collect();
    let mut others = known.and_then(|known| rest::rest(cx, io, &repo.root, &below, what, &known));
    // `rg` may find more in the files that these leave out.
    let narrowed = no_tests || files.globs.is_some();
    if let Some(others) = &mut others {
        others.retain(|r| !(no_tests && is_test(&r.path)) && files.globs_keep(&r.path));
    }
    if hits.is_empty() {
        if let Some(others) = others.as_mut().filter(|o| !o.is_empty() && hidden == 0) {
            let line = format!("no use of {what} that the syntax shows; {}", counted(others, what, narrowed));
            if names_only {
                return Ok(print_files(repo, &symbols, &[], others, &line, io));
            }
            io.out.line(line.as_bytes());
            if !wanted.is_empty() {
                others.retain(|r| r.what < rest::NO_CODE);
            }
            print_rest(repo, others, what, io);
            return Ok(1);
        }
        let text = match hidden {
            0 => format!("refs: no use of {what} in {}", repo.root.display()),
            _ if wanted == [RefKind::Inherit] && !files.narrow() && !no_tests => format!("refs: nothing inherits from {what} in {}", repo.root.display()),
            n => {
                let kinds = (!wanted.is_empty()).then(|| format!("-k {}", wanted.iter().map(|k| k.text()).collect::<Vec<_>>().join(",")));
                let given = [
                    (!files.paths.is_empty()).then(|| "this path".to_string()),
                    files.globs.is_some().then(|| "-g".into()),
                    kinds,
                    files.package.is_some().then(|| "-p".into()),
                    files.language.is_some().then(|| "-t".into()),
                    no_tests.then(|| "--no-tests".into()),
                ];
                format!("refs: no use of {what} with {}; the whole repository has {n}", given.into_iter().flatten().collect::<Vec<_>>().join(" and "))
            }
        };
        let mut text = text + &left.summary();
        if let (Names::One(name), true) = (&wanted_names, hidden > 0 && !files.paths.is_empty()) {
            text += &declared_there(&symbols, asked.as_deref().unwrap_or(name), name, files);
        }
        if !wanted.is_empty() && let Some(others) = &others {
            text += &format!("; {}", counted(others, what, narrowed));
        }
        return Ok(nothing(&symbols, &text, io));
    }
    let paths = hits.iter().filter(|h| h.last).count();
    let uses = if hits.len() == 1 { "1 use".into() } else { format!("{} uses", hits.len()) };
    let uses = if paths == 0 { uses } else { format!("{uses} ({paths} in the paths of imports, shown last)") };
    let head = match (&wanted_names, declared) {
        (Names::All(_), _) if used == 1 => format!("{uses} of 1 name that matches {what}; the syntax does not tell which declaration of a name is used"),
        (Names::All(_), _) => format!("{uses} of {used} names that match {what}; the syntax does not tell which declaration of a name is used"),
        (_, 0) => format!("{uses} of the name {what}; no declaration here has it"),
        _ if !groups.is_empty() => format!("{uses} of the name {what}"),
        (_, 1) if prototypes > 0 => format!("{uses} of the name {what}; 1 definition has it, with {prototypes} prototype{}", if prototypes == 1 { "" } else { "s" }),
        (_, 1) => format!("{uses} of the name {what}; 1 declaration has it"),
        (_, n) if listed.is_empty() => format!("{uses} of the name {what}; {n} declarations have it (redvig def {what}), and the syntax does not tell which one is used{}", if java { format!("; refs TYPE.{what} has those of one type first") } else { String::new() }),
        (_, n) if hits.len() > MAX_NUMBERED => format!("{uses} of the name {what}; {n} declarations have it; with a path or -g, each use gets the number of its own where the syntax tells it"),
        (_, n) if numbered == 0 => format!("{uses} of the name {what}; {n} declarations have it, and the syntax does not tell which one is used"),
        (_, n) if numbered == hits.len() => format!("{uses} of the name {what}; {n} declarations have it, and each use has the number of its own"),
        (_, n) => format!("{uses} of the name {what}; {n} declarations have it, and the number of its own stands at {numbered} of the uses: for the others the syntax does not tell it"),
    };
    let mut head = head;
    if unfit > 0 {
        let what = if wanted[0] == RefKind::Call { "cannot be called" } else if unfit == 1 { "is no type" } else { "are no types" };
        head += &format!(", besides {unfit} that {what}");
    }
    if let (Names::One(_), [RefKind::Inherit]) = (&wanted_names, wanted) {
        // Without this, an agent asks for the types below each type of the answer.
        head += &match hits.iter().filter(|h| h.label.contains(" through ")).count() {
            0 if files.narrow() || no_tests => "; the types below them were searched too".to_string(),
            0 => "; nothing inherits from these types in turn".to_string(),
            n => format!("; all levels are here, {n} of them through another type"),
        };
    }
    head += &left.summary();
    if let Some(others) = &others {
        head += &format!("; {}", counted(others, what, narrowed));
    }
    if names_only {
        return Ok(print_files(repo, &symbols, &hits, others.as_deref().unwrap_or_default(), &head, io));
    }
    io.out.line(head.as_bytes());
    print(repo, &symbols, &listed, io);
    if groups.is_empty() {
        print(repo, &symbols, &hits, io);
    }
    let mut at = 0;
    for (fit, n) in groups {
        let asked = asked.as_deref().unwrap_or(what);
        let title = match fit {
            Fit::Sure => format!("surely {asked}, {n}:"),
            Fit::Related => format!("of a type above or below it, which can be {asked} when it runs, {n}:"),
            _ => format!("not known, because the code does not show the type plainly, {n}:"),
        };
        io.out.line(title.as_bytes());
        print(repo, &symbols, &hits[at..at + n], io);
        at += n;
    }
    let mut others = others.unwrap_or_default();
    if !wanted.is_empty() {
        others.retain(|r| r.what < rest::NO_CODE);
    }
    if at > 0 && !others.is_empty() {
        io.out.line(format!("other lines with the word {what}:").as_bytes());
    }
    print_rest(repo, &others, what, io);
    Ok(0)
}

/// Writes into the label of each use the number of the declaration that it means, where the file itself tells it: by an
/// import of the name or of its module, by the type before it as in `Shop.open`, or by the scopes around a name without
/// anything before it. In doubt there is no number.
/// Returns how many have one.
fn number(symbols: &Symbols, types: &receiver::Types, listed: &[Hit], hits: &mut [Hit]) -> usize {
    let files: Vec<&mut [Hit]> = hits.chunk_by_mut(|a, b| (a.part, a.file) == (b.part, b.file)).collect();
    // Whether the type around a declaration can inherit another one of this name.
    let heirs: Vec<bool> = listed.par_iter().map_init(Extractor::default, |extractor, h| {
        let part = &symbols.parts[h.part];
        let (path, text) = (part.path(h.file), part.text(h.file));
        let parsed = languages::of(&path, text).and_then(|l| extractor.parse(l, text));
        parsed.is_none_or(|p| p.decls.iter().find(|d| d.name.start == h.offset).is_none_or(|d| inherits(&p, text, d.parent)))
    }).collect();
    let one = |extractor: &mut Extractor, hits: &mut [Hit]| -> usize {
        let part = &symbols.parts[hits[0].part];
        let (path, text) = (part.path(hits[0].file), part.text(hits[0].file).to_vec());
        let Some(language) = languages::of(&path, &text) else { return 0 };
        let java = LANGUAGES[language].name == "java";
        // A name of a type needs no more than the imports.
        let member = |h: &Hit| java && (h.label.starts_with("call") || h.label.starts_with("other"));
        let read = if hits.iter().any(member) { types.parsed(hits[0].part, hits[0].file) } else { extractor.parse(language, &text).map(Arc::new) };
        let Some(parsed) = read else { return 0 };
        // Only few files need it, and it costs as much as all the rest.
        let mut tree: Option<Option<tree_sitter::Tree>> = None;
        let mut place = Place { path, language, text, parsed, name: 0..0, kind: None };
        let mut count = 0;
        for hit in hits {
            let Some(r) = place.parsed.refs.iter().find(|r| r.name.start == hit.offset) else { continue };
            let around = r.parent;
            (place.name, place.kind) = (r.name.clone(), Some(r.kind));
            let bound = bound(&place);
            let (mut all, contradicted) = candidates(symbols, &place, &bound);
            let same = |f: &Found, h: &Hit| (h.part, h.file, h.offset) == (f.part, f.file, f.decl.name_start);
            all.retain(|c| listed.iter().any(|h| same(&c.1, h)));
            let mut give = |i: usize, hit: &mut Hit| {
                let end = hit.label.find(' ').unwrap_or(hit.label.len());
                hit.label.insert_str(end, &format!(" [{}]", i + 1));
                count += 1;
            };
            if member(hit)
                && let Some(id) = types.member(hit.part, hit.file, hit.offset)
            {
                if let Some(i) = listed.iter().position(|h| (h.part, h.file, h.offset) == id) {
                    give(i, hit);
                }
                continue;
            }
            // The name of a field or of a parameter, and not what the scopes around it mean by the name.
            if place.kind != Some(RefKind::Call) && (is_key(&place) || (is_short(&place) && is_taken(&place, tree.get_or_insert_with(|| extractor.tree(language, &place.text)).as_ref()))) {
                let tree = tree.get_or_insert_with(|| extractor.tree(language, &place.text));
                let of = tree.as_ref().and_then(|t| structure(&place, t));
                let mut fields = all.iter().filter(|c| c.0 <= 3 && c.1.decl.kind == Kind::Field && c.1.chain.iter().rev().nth(1) == of.as_ref());
                if let (Some((_, f)), None) = (fields.next(), fields.next())
                    && let Some(i) = listed.iter().position(|h| same(f, h))
                {
                    give(i, hit);
                }
                continue;
            }
            let named: Vec<&Found> = all.iter().map(|c| &c.1).filter(|f| bound.iter().any(|b| b.names(symbols, &place, f))).collect();
            let before = place.text[..place.name.start].trim_ascii_end();
            // `->` is a member in C, and the start of a body elsewhere.
            let arrow = LANGUAGES[language].imports == Imports::Files && before.ends_with(b"->");
            let alone = !arrow && ![&b"."[..], b"::", b"#"].iter().any(|s| before.ends_with(s));
            let found = match named[..] {
                [f] => f,
                [] if alone && bound.is_empty() && !contradicted => {
                    match in_scope(&place, &mut || tree.get_or_insert_with(|| extractor.tree(language, &place.text)).clone(), around, &all) {
                        Some(f) => f,
                        None => continue,
                    }
                }
                [] => {
                    // `Shop.open`, where this file knows one `Shop` that has it.
                    let word = |b: &u8| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'$' || *b >= 0x80;
                    let Some(rest) = before.strip_suffix(b".").or_else(|| before.strip_suffix(b"::")) else { continue };
                    let owner = &rest[rest.len() - rest.iter().rev().take_while(|b| word(b)).count()..];
                    let of: Vec<_> = all.iter().filter(|c| c.0 <= 3 && c.1.chain.len() > 1 && c.1.chain[c.1.chain.len() - 2].as_bytes() == owner).collect();
                    // An import of this very name says which one it is, also when that one is not in the repository.
                    let last = |i: &crate::symbols::extract::Import| place.text[i.path.clone()].rsplit(|b| !word(b)).next() == Some(owner);
                    let imported = place.parsed.imports.iter().any(|i| !i.wildcard && last(i));
                    let near = if imported { 1 } else { of.iter().map(|c| c.0).min().unwrap_or(4) };
                    let mut of = of.into_iter().filter(|c| c.0 == near);
                    match (of.next(), of.next()) {
                        (Some((_, f)), None) => f,
                        _ => continue,
                    }
                }
                _ => continue,
            };
            let Some(i) = listed.iter().position(|h| same(found, h)) else { continue };
            // `Shop.open(1)` can be an `open` that `Shop` inherits.
            if !alone && named.is_empty() && overloads(language) && heirs[i] {
                continue;
            }
            give(i, hit);
        }
        count
    };
    files.into_par_iter().map_init(Extractor::default, one).sum()
}

/// Whether a name stands before its value: `Info { exact: None }`, `draw(width=1)`, and `new Info { Exact = 1 }`; or is
/// the short form of it, as `Info { exact }`.
fn is_key(place: &Place) -> bool {
    let (before, after) = (place.text[..place.name.start].trim_ascii_end(), place.text[place.name.end..].trim_ascii_start());
    let language = LANGUAGES[place.language].name;
    let first = [&b"("[..], b",", b"{"].iter().any(|b| before.ends_with(b));
    let colon = after.starts_with(b":") && !after.starts_with(b"::");
    let equal = after.starts_with(b"=") && !after.starts_with(b"==") && !after.starts_with(b"=>");
    match language {
        // With a comment or an attribute before it too.
        "rust" => colon || (first && !before.ends_with(b"(") && (after.starts_with(b",") || after.starts_with(b"}"))),
        "python" | "kotlin" => first && equal,
        "csharp" => first && (colon || equal),
        // `{ name }` is a use of the name, but for `let { name } = …`, which `is_taken` knows.
        "javascript" | "typescript" | "tsx" => first && colon && !before.ends_with(b"("),
        // A key of a map in Go looks the same.
        "go" | "c" | "cpp" => (first && colon && !before.ends_with(b"(")) || (language != "go" && before.ends_with(b".") && equal),
        _ => false,
    }
}

/// `{ name }` or `{ a, name }` in JavaScript.
fn is_short(place: &Place) -> bool {
    let (before, after) = (place.text[..place.name.start].trim_ascii_end(), place.text[place.name.end..].trim_ascii_start());
    LANGUAGES[place.language].naming == Naming::Npm && (before.ends_with(b"{") || before.ends_with(b",")) && [&b","[..], b"}", b"="].iter().any(|a| after.starts_with(a))
}

/// Whether the short form takes a field out of an object.
fn is_taken(place: &Place, tree: Option<&tree_sitter::Tree>) -> bool {
    let node = tree.and_then(|t| t.root_node().descendant_for_byte_range(place.name.start, place.name.end));
    node.is_none_or(|n| n.kind() == "shorthand_property_identifier_pattern")
}

/// The type whose field a key names: `Info` in `Info { exact: None }` of Rust and in `Info{Exact: 1}` of Go.
fn structure(place: &Place, tree: &tree_sitter::Tree) -> Option<String> {
    let mut node = tree.root_node().descendant_for_byte_range(place.name.start, place.name.end)?;
    // Up to the braces around it.
    while !matches!(node.kind(), "field_initializer_list" | "struct_pattern" | "literal_value") {
        if node.child_by_field_name("value").is_some_and(|v| v.start_byte() <= place.name.start && place.name.end <= v.end_byte()) {
            return None;
        }
        node = node.parent()?;
    }
    let of = if node.kind() == "struct_pattern" { node } else { node.parent()? };
    let named = of.child_by_field_name(if of.kind() == "struct_expression" { "name" } else { "type" })?;
    let text = place.text[named.byte_range()].split(|b| *b == b'<' || *b == b'[').next()?;
    let last = text.rsplit(|b| matches!(b, b':' | b'.')).next()?.trim_ascii();
    (!last.is_empty() && last != b"Self").then(|| show_bytes(last))
}

/// Whether a name without anything before it can be a member of a type around it.
fn members(language: usize) -> bool {
    matches!(LANGUAGES[language].name, "java" | "kotlin" | "csharp")
}

/// Whether one type can have several methods of one name.
fn overloads(language: usize) -> bool {
    members(language) || LANGUAGES[language].name == "cpp"
}

/// Whether a type has members that are not in it. Unknown where the type is elsewhere, as for a method of C++ outside of it.
fn inherits(parsed: &Parsed, text: &[u8], decl: u32) -> bool {
    let Some(d) = parsed.decls.get(decl as usize) else { return true };
    // The other parts of a `partial class` in C# can name a base.
    let partial = text[d.range.start..d.name.start].split(|b| b.is_ascii_whitespace()).any(|w| w == b"partial");
    partial || parsed.refs.iter().any(|r| r.kind == RefKind::Inherit && r.parent == decl)
}

/// The declaration that a name without anything before it means by the scopes around it; `None` in doubt. `around`: the
/// declaration that the name is in.
fn in_scope<'a>(place: &Place, tree: &mut dyn FnMut() -> Option<tree_sitter::Tree>, around: u32, all: &'a [(usize, Found)]) -> Option<&'a Found> {
    let decls = &place.parsed.decls;
    let only = |found: Vec<&'a Found>| if let [f] = found[..] { Some(f) } else { None };
    let own = |f: &Found| decls.iter().find(|d| d.name.start == f.decl.name_start);
    let here = || all.iter().filter(|c| c.0 == 0).map(|c| &c.1);
    // What the header of a type names is not looked for in the type.
    let first = if place.kind == Some(RefKind::Inherit) { decls.get(around as usize).map_or(NONE, |d| d.parent) } else { around };
    let mut scopes = Vec::new();
    let mut at = first;
    while let Some(d) = decls.get(at as usize) {
        scopes.push(at);
        at = d.parent;
    }
    let (language, imports) = (LANGUAGES[place.language].name, LANGUAGES[place.language].imports);
    // A function in a function.
    let nested = |f: &Found| own(f).is_none_or(|d| scopes.contains(&d.parent) && !decls[d.parent as usize].kind.is_type());
    if here().any(nested) {
        return None;
    }
    if members(place.language) {
        let mut member = None;
        for scope in &scopes {
            let d = &decls[*scope as usize];
            // `fun Door.f() { shut() }`
            if language == "kotlin" && place.text[..d.name.start].trim_ascii_end().ends_with(b".") {
                return None;
            }
            if !d.kind.is_type() {
                continue;
            }
            if inherits(&place.parsed, &place.text, *scope) {
                return None;
            }
            let found: Vec<&Found> = here().filter(|f| own(f).is_some_and(|o| o.parent == *scope)).collect();
            if !found.is_empty() {
                member = Some(only(found)?);
                break;
            }
        }
        // The body of an anonymous class, and a lambda of Kotlin with a receiver, bring names of a type that is not here.
        let tree = tree()?;
        let mut node = tree.root_node().descendant_for_byte_range(place.name.start, place.name.end);
        while let Some(n) = node {
            let parent = n.parent();
            let anonymous = n.kind() == "class_body" && parent.is_some_and(|p| matches!(p.kind(), "object_creation_expression" | "enum_constant"));
            if anonymous || matches!(n.kind(), "lambda_literal" | "object_literal") {
                return None;
            }
            node = parent;
        }
        if member.is_some() {
            return member;
        }
        // A companion object.
        if language == "kotlin" && here().any(|f| f.chain.len() > 1) {
            return None;
        }
    } else if scopes.iter().any(|s| {
        let d = &decls[*s as usize];
        d.kind == Kind::Module || (language == "cpp" && (d.kind.is_type() || d.owner.is_some()))
    }) || (language == "python" && decls.get(first as usize).is_some_and(|d| d.kind.is_type()))
    {
        return None;
    }
    // A package sees its own types, and in Go all that is declared beside a file.
    let package = |f: &Found| imports == Imports::Directories || (imports == Imports::Packages && f.decl.kind.is_type());
    let top: Vec<&(usize, Found)> = all.iter().filter(|c| c.0 <= 2 && c.1.chain.len() == 1).collect();
    // In Kotlin, another file of the package can have the function with other parameters.
    if overloads(place.language) && top.len() > 1 && top.iter().any(|c| c.1.decl.kind.is_callable()) {
        return None;
    }
    let near = top.iter().map(|c| c.0).min()?;
    only(top.iter().filter(|c| c.0 == near && (near == 0 || (near == 2 && package(&c.1)))).map(|c| &c.1).collect())
}

/// The lines that have a use or a declaration of a name; `None` when they are too many.
fn known(symbols: &Symbols, tables: &[Vec<usize>], name: &str) -> Option<Known> {
    let mut places: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    let mut count = 0;
    for (p, names) in tables.iter().enumerate() {
        let table = &symbols.parts[p].table;
        for r in names.iter().flat_map(|n| table.refs_to(*n)) {
            let file = match r.around {
                Around::Decl(d) => table.file_of(d),
                Around::File(f) => f,
            };
            if symbols.counts(p, file) {
                places.entry((p, file)).or_default().push(r.start);
                count += 1;
            }
        }
        if count > MAX_KNOWN {
            return None;
        }
    }
    for f in declarations(symbols, name) {
        places.entry((f.part, f.file)).or_default().push(f.decl.name_start);
    }
    let lines = |((p, file), offsets): ((usize, usize), Vec<usize>)| {
        let part = &symbols.parts[p];
        (part.path(file), offsets.into_iter().map(|o| line_start(part.text(file), o)).collect())
    };
    Some(places.into_iter().map(lines).collect())
}

/// How many other lines there are, by what is around the word. `narrowed`: only in the files that a filter left.
fn counted(others: &[rest::Rest], name: &str, narrowed: bool) -> String {
    let place = if narrowed { " in the files that are left" } else { "" };
    if others.is_empty() {
        return format!("rg -w {name} finds no other line{place}");
    }
    if rest::unread(others) {
        return format!("{} other lines have the word, not shown: rg -nw {name}", others.len());
    }
    let kinds = WHAT.iter().enumerate().map(|(i, w)| (others.iter().filter(|r| r.what == i).count(), w)).filter(|k| k.0 > 0);
    let kinds: Vec<String> = kinds.map(|(n, w)| format!("{n} {w}")).collect();
    let (lines, have) = if others.len() == 1 { ("line", "has") } else { ("lines", "have") };
    format!("{} other {lines} {have} the word ({}), and rg -w {name} finds no more{place}", others.len(), kinds.join(", "))
}

fn print_rest(repo: &Repository, others: &[rest::Rest], name: &str, io: &mut Io) {
    if rest::unread(others) {
        return;
    }
    for r in others.iter().take(MAX_REST) {
        let line = format!(":{}: {}: {}", r.line, WHAT[r.what], r.text);
        if !io.out.line(&[&repo.show(&r.path)[..], line.as_bytes()].concat()) {
            return;
        }
    }
    if others.len() > MAX_REST {
        io.out.line(format!("{} more: rg -nw {name}", others.len() - MAX_REST).as_bytes());
    }
}

pub fn symbols(cx: &Context, args: Vec<OsString>, io: &mut Io) -> Result<i32, String> {
    let mut parser = lexopt::Parser::from_args(args);
    let (mut free, mut globs, mut wanted, mut files) = (Vec::new(), Vec::new(), Vec::new(), Files::default());
    let (mut form, mut ignore_case, mut qualified) = (Form::Regex, false, false);
    while let Some(a) = parser.next().map_err(|e| e.to_string())? {
        match a {
            Short('e') | Long("regex") => form = Form::Regex,
            Short('g') => globs.push(text(value(&mut parser)?)?),
            // After the pattern, a glob is for files, as in rg.
            Long("glob") => match parser.optional_value() {
                Some(glob) => globs.push(text(glob)?),
                None if free.is_empty() => form = Form::Glob,
                None => match parser.next().map_err(|e| e.to_string())? {
                    Some(Value(v)) if v.to_string_lossy().contains(['*', '?', '{', '!']) => globs.push(text(v)?),
                    Some(Value(v)) => {
                        form = Form::Glob;
                        free.push(v);
                    }
                    None => form = Form::Glob,
                    Some(_) => return Err("--glob after the PATTERN needs a glob for files, as in --glob 'src/**'".into()),
                },
            },
            Long("camel") => form = Form::Camel,
            Long("qualified") => qualified = true,
            Short('i') | Long("ignore-case") => ignore_case = true,
            Short('k') | Long("kind") => wanted = kinds(value(&mut parser)?, Kind::ALL, Kind::text)?,
            Short('p') | Long("package") => files.set_package(value(&mut parser)?)?,
            Short('t') | Long("type") => {
                let language = value(&mut parser)?;
                if let Some(kind) = language.to_str().filter(|k| k.split(',').all(|a| Kind::named(a).is_some())) {
                    wanted = kinds(kind.into(), Kind::ALL, Kind::text)?;
                } else {
                    files.set_language(language)?;
                }
            }
            Short('n') => {}
            Value(v) => free.push(v),
            other => return Err(unsupported(other)),
        }
    }
    if free.is_empty() {
        return Err("a PATTERN is missing".into());
    }
    let (patterns, paths) = split_args(cx, free)?;
    let repo = Repository::around(cx, &cx.cwd);
    files.paths = paths.iter().map(|p| repo.relative(cx, p)).collect::<Answer<_>>()?;
    files.set_globs(cx, &repo.root, &globs)?;
    each_name(patterns, |pattern| {
        let pattern = Pattern::new(pattern, form, qualified, ignore_case)?;
        let (symbols, hits) = repo.ask(cx, io, |symbols| matching(symbols, &pattern, &wanted, &files))?;
        if hits.is_empty() {
            return Ok(nothing(&symbols, &format!("symbols: no declaration matches {}", pattern.text), io));
        }
        print(&repo, &symbols, &hits, io);
        Ok(0)
    })
}

fn matching(symbols: &Symbols, pattern: &Pattern, wanted: &[Kind], files: &Files) -> Vec<Hit> {
    let one = |(p, n): (usize, usize)| {
        let part = &symbols.parts[p];
        part.table
            .named(n)
            .filter(|d| wanted.is_empty() || wanted.contains(&part.table.decl(*d).kind))
            .map(|d| (part.table.file_of(d), d))
            .filter(|(file, d)| pattern.qualified.is_none() || pattern.fits_qualified(&part.qualified(*file, *d)))
            .filter(|(file, _)| symbols.counts(p, *file) && files.keep(symbols, p, *file))
            .map(|(file, d)| Found::new(symbols, p, file, d).hit(symbols, ""))
            .collect::<Vec<_>>()
    };
    let mut hits: Vec<Hit> = names(symbols, pattern).flat_map_iter(one).collect();
    sort(symbols, &mut hits);
    hits
}

/// With more declarations than this in all, `outline` prints names in place of signatures.
const MANY: usize = 100;
/// Names are joined to lines of about this length.
const NAMES_LINE: usize = 110;

pub fn outline(cx: &Context, args: Vec<OsString>, io: &mut Io) -> Result<i32, String> {
    let mut parser = lexopt::Parser::from_args(args);
    let (mut files, mut full) = (Vec::<(String, Vec<usize>)>::new(), false);
    while let Some(a) = parser.next().map_err(|e| e.to_string())? {
        match a {
            Long("full") => full = true,
            Value(v) => {
                let (file, lines) = file_and_lines(cx, text(v)?);
                match files.last_mut().filter(|(f, l)| *f == file && !l.is_empty() && !lines.is_empty()) {
                    Some((_, more)) => more.extend(lines),
                    None => files.push((file, lines)),
                }
            }
            other => return Err(unsupported(other)),
        }
    }
    if files.is_empty() {
        return Err("a FILE is missing".into());
    }
    let named = files.len() > 1;
    // As for `cat`: one that cannot be read does not hide the others.
    let mut code = 0;
    let mut read = Vec::new();
    for (file, lines) in &files {
        match Outline::new(cx, file, lines) {
            Ok(one) => read.push(one),
            Err(e) if !named => return Err(e),
            Err(e) => {
                let _ = writeln!(io.err, "outline: {e}");
                code = 2;
            }
        }
    }
    let count: usize = read.iter().map(|o| o.shown.len()).sum();
    let names = count > MANY && !full;
    for one in &read {
        if !one.print(named, names, io) {
            return Ok(code);
        }
    }
    if names {
        let _ = writeln!(io.err, "outline: {count} declarations, so most have only lines and name; FILE:LINE,LINE shows those around lines, --full all signatures");
    }
    Ok(code)
}

/// `FILE:LINE,LINE`, unless a file has this name.
fn file_and_lines(cx: &Context, arg: String) -> (String, Vec<usize>) {
    let split = arg.rsplit_once(':').and_then(|(file, lines)| {
        let lines = lines.split(',').map(|l| l.parse().ok().filter(|n| *n > 0)).collect::<Option<Vec<usize>>>()?;
        Some((file.to_string(), lines))
    });
    split.filter(|_| !cx.cwd.join(&arg).exists()).unwrap_or((arg, Vec::new()))
}

struct Outline<'a> {
    file: &'a str,
    package: Option<Vec<u8>>,
    source: Vec<u8>,
    parsed: Parsed,
    /// The declarations to print, each with its depth and lines.
    shown: Vec<(usize, usize, String)>,
    /// Asked for, but in no declaration.
    outside: Vec<usize>,
}

impl<'a> Outline<'a> {
    fn new(cx: &Context, file: &'a str, wanted: &[usize]) -> Answer<Self> {
        let (path, source) = read(cx, file)?;
        let root = Repository::around(cx, path.parent().unwrap_or(&path)).root;
        let place = path.strip_prefix(&root).map(path_bytes).unwrap_or_default();
        // To parse is slow only at the start, when the query of the language is compiled. The index is not compared with
        // the disk, only this file with its contents there; an ignored file is not in it.
        let known = cx.home.as_deref().filter(|_| wanted.is_empty()).and_then(|home| crate::symbols::stored(home, &root, &place, &source));
        let (language, parsed) = known.map_or_else(|| parsed(&path, &source, file), Ok)?;
        let declared = parsed.package.as_ref().map(|p| &source[p.clone()]);
        let package = Packages::new(&root).of(LANGUAGES[language].naming, &place, declared);
        let package = match (&package.declared, &package.name) {
            (Some(declared), Some(name)) => Some([b"package ", &declared[..], b" (", name, b")"].concat()),
            (Some(name), None) | (None, Some(name)) => Some([b"package ", &name[..]].concat()),
            // Its directory is in FILE.
            (None, None) => None,
        };
        let mut lines = Lines::new(&source);
        let mut depths: Vec<usize> = Vec::with_capacity(parsed.decls.len());
        let (mut shown, mut outside) = (Vec::new(), wanted.to_vec());
        for (i, d) in parsed.decls.iter().enumerate() {
            let depth = if d.parent == NONE { 0 } else { depths[d.parent as usize] + 1 };
            depths.push(depth);
            // With its annotations, which can be above the name.
            let first = if wanted.is_empty() { 0 } else { lines.at(d.range.start) };
            let range = lines.range(&source, (d.name.start, d.range.end));
            let last = range.rsplit('-').next().and_then(|l| l.parse().ok()).unwrap_or(first);
            let around = |l: &usize| (first..=last).contains(l);
            if wanted.is_empty() || wanted.iter().any(around) {
                outside.retain(|l| !around(l));
                shown.push((i, depth, range));
            }
        }
        Ok(Outline { file, package, source, parsed, shown, outside })
    }

    /// `false` when the output is full.
    fn print(&self, named: bool, names: bool, io: &mut Io) -> bool {
        if named {
            io.out.line(format!("{}:", self.file).as_bytes());
        }
        if let Some(package) = &self.package {
            io.out.line(package);
        }
        let mut joined = String::new();
        for (n, (i, depth, range)) in self.shown.iter().enumerate() {
            let d = &self.parsed.decls[*i];
            let next = self.shown.get(n + 1).map(|(_, depth, _)| *depth);
            if names && next.is_none_or(|next| next <= *depth) {
                let name = if d.name.is_empty() { d.signature.clone() } else { d.name.clone() };
                let start = if joined.is_empty() { "  ".repeat(*depth) } else { ", ".into() };
                joined += &format!("{start}{range} {}", one_line(&self.source[name]));
                if next == Some(*depth) && joined.len() < NAMES_LINE {
                    continue;
                }
                if !io.out.line(std::mem::take(&mut joined).as_bytes()) {
                    return false;
                }
                continue;
            }
            if !joined.is_empty() {
                io.out.line(std::mem::take(&mut joined).as_bytes());
            }
            if !io.out.line(format!("{range}: {}{}", "  ".repeat(*depth), one_line(&self.source[d.signature.clone()])).as_bytes()) {
                return false;
            }
        }
        if !joined.is_empty() && !io.out.line(joined.as_bytes()) {
            return false;
        }
        for line in &self.outside {
            let _ = writeln!(io.err, "outline: {}: line {line} is in no declaration", self.file);
        }
        if self.parsed.partial {
            let _ = writeln!(io.err, "outline: the parser did not understand a part of {}: declarations can be missing", self.file);
        }
        true
    }
}

/// The files with their number of declarations, and what they import, each with its number of files.
type Contents = (Vec<(Vec<u8>, usize)>, BTreeMap<Vec<u8>, usize>);

fn contents<'a>(symbols: &Symbols, all: impl Iterator<Item = &'a (usize, usize)>) -> Contents {
    let (mut files, mut imports) = (Vec::new(), BTreeMap::<Vec<u8>, usize>::new());
    for &(p, f) in all {
        let part = &symbols.parts[p];
        let record = part.table.file(f);
        let Some(language) = record.language.map(|l| &LANGUAGES[l]) else { continue };
        files.push((part.path(f), record.decls.len()));
        let mut of_file: Vec<&[u8]> = record.imports.clone().map(|i| {
            let (path, flags) = part.table.import(i);
            // `a.b.C` is of `a.b`, and the static `a.b.C.d` of `a.b.C`.
            let whole = language.imports != Imports::Packages || flags & WILDCARD != 0;
            let last = path.iter().rposition(|b| *b == b'.');
            if whole { path } else { last.map_or(path, |i| &path[..i]) }
        }).collect();
        of_file.sort_unstable();
        of_file.dedup();
        of_file.into_iter().for_each(|i| *imports.entry(i.to_vec()).or_default() += 1);
    }
    files.sort_by(|a, b| order(&a.0, &b.0));
    (files, imports)
}

pub fn package(cx: &Context, args: Vec<OsString>, io: &mut Io) -> Result<i32, String> {
    let mut parser = lexopt::Parser::from_args(args);
    let (mut name, mut form, mut ignore_case, mut only) = (None, None, false, Files::default());
    let mut dir = None;
    while let Some(a) = parser.next().map_err(|e| e.to_string())? {
        match a {
            Short('e') | Long("regex") => form = Some(Form::Regex),
            Long("glob") => form = Some(Form::Glob),
            Short('i') | Long("ignore-case") => ignore_case = true,
            Short('t') | Long("type") => only.set_language(value(&mut parser)?)?,
            Value(v) if name.is_none() => name = Some(text(v)?),
            Value(v) if dir.is_none() => dir = Some(v),
            Value(_) => return Err("use package NAME DIR with one directory".into()),
            other => return Err(unsupported(other)),
        }
    }
    let repo = Repository::around(cx, &cx.cwd);
    if let Some(dir) = dir {
        if !cx.cwd.join(&dir).is_dir() {
            return Err("use package NAME DIR with a directory".into());
        }
        only.paths.push(repo.relative(cx, &dir)?);
    }
    let count = |n: usize| if n == 1 { "1 file".to_string() } else { format!("{n} files") };
    let pattern = match (&name, form) {
        (_, None) if ignore_case => return Err("-i needs --regex or --glob".into()),
        (None, Some(_)) => return Err("a PATTERN is missing".into()),
        (Some(name), Some(form)) => Some(names::package(name, form, ignore_case)?),
        (_, None) => None,
    };
    let line = |p: &Package, files: usize| {
        let mut line = format!("{}: {}", show_bytes(p.title()), count(files));
        if let (Some(_), Some(dir)) = (&p.name, &p.dir) {
            line += &format!(" in {}", show_bytes(dir));
        }
        // `gopkg.in/yaml.v3` calls itself `yaml`.
        match &p.declared {
            Some(d) if p.title().rsplit(|b| *b == b'/').next() != Some(d) => line + &format!(" (package {})", show_bytes(d)),
            _ => line,
        }
    };
    let wanted = name.as_ref().filter(|_| pattern.is_none()).map(|n| n.trim_end_matches('/').as_bytes().to_vec());
    // A list of packages only counts files: a directory that lost one differs. The files of one package are checked.
    let look = if wanted.is_none() { Look::Names } else { Look::Shown };
    let (symbols, (all, details)) = repo.ask_looking(cx, io, look, |symbols| {
        let files: Vec<(usize, usize)> = symbols.files().filter(|(p, f)| only.keep(symbols, *p, *f)).collect();
        let packages = files.into_iter().filter_map(|(p, f)| Some((symbols.package(p, f)?, (p, f))));
        let mut all: BTreeMap<Package, Vec<(usize, usize)>> = BTreeMap::new();
        for (package, file) in packages {
            all.entry(package).or_default().push(file);
        }
        if let Some(pattern) = &pattern {
            all.retain(|p, _| p.names().any(|n| pattern.is_match(n).unwrap_or(false)));
        } else if let Some(wanted) = &wanted {
            // A directory or an import path is one package; many can declare the same name.
            let exact = all.keys().any(|p| p.is(wanted));
            let declared = all.keys().any(|p| p.is_declared(wanted));
            all.retain(|p, _| if exact { p.is(wanted) } else if declared { p.is_declared(wanted) } else { p.is_in(wanted) });
        }
        let shown: Vec<(usize, usize)> = if wanted.is_some() { all.values().flatten().copied().collect() } else { Vec::new() };
        shown.into_par_iter().for_each(|(p, f)| {
            symbols.counts(p, f);
        });
        // One package, or those of one directory: a Go package and its tests.
        let place = all.keys().next().map(|p| &p.dir);
        let one = all.len() == 1 || place.is_some_and(|d| d.is_some() && all.keys().all(|p| p.dir == *d));
        let details = (one && all.keys().any(|p| wanted.as_ref().is_some_and(|w| p.is(w) || p.is_declared(w)))).then(|| contents(symbols, all.values().flatten()));
        (all.into_iter().map(|(p, files)| (p, files.len())).collect::<Vec<_>>(), details)
    })?;
    let Some((first, _)) = all.first() else {
        let what = name.map_or("no package matches".into(), |n| if pattern.is_some() { "no package matches".into() } else { format!("no package {n}") });
        return Ok(nothing(&symbols, &format!("package: {what} in {}", repo.root.display()), io));
    };
    let Some((files, imports)) = details else {
        let mut all: Vec<_> = all.iter().collect();
        all.sort_by_key(|(p, _)| p.title());
        for (package, files) in all {
            if !io.out.line(line(package, *files).as_bytes()) {
                break;
            }
        }
        return Ok(0);
    };
    if let [(package, files)] = &all[..] {
        io.out.line(line(package, *files).as_bytes());
    } else {
        io.out.line(format!("{}: {}", show_bytes(first.dir.as_deref().unwrap_or_default()), count(files.len())).as_bytes());
        for (package, files) in &all {
            io.out.line(format!("package {}", line(package, *files)).as_bytes());
        }
    }
    for (path, decls) in &files {
        io.out.line(format!("{}: {decls} declaration{}", show_bytes(&repo.show(path)), if *decls == 1 { "" } else { "s" }).as_bytes());
    }
    for (import, files) in &imports {
        io.out.line(format!("imports {} in {}", show_bytes(import), count(*files)).as_bytes());
    }
    Ok(0)
}
