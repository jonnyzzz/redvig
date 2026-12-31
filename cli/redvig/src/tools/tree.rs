//! Which files a command works on: the arguments, the ignore rules, and the
//! filters, answered from the index where it applies and from the disk
//! otherwise. The result is sorted by path.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use globset::GlobSet;
use ignore::overrides::Override;
use ignore::types::Types;
use ignore::{WalkBuilder, WalkState};
use rayon::prelude::*;

use super::Context;
use crate::index::manifest::{BINARY, LINK, LIVE, SHOWN, SPECIAL, order};
use crate::index::trigram::Query;
use crate::index::{Index, Look, Shown, Snapshot, bytes_path, git_root, join, path_bytes};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    File,
    Dir,
    Link,
    /// A socket, a pipe, or a device: listed, never read.
    Special,
}

/// Where an entry comes from: one path argument.
pub struct Scope {
    pub abs: PathBuf,
    /// What stands before a relative path in the output.
    prefix: Vec<u8>,
}

pub struct Entry {
    pub scope: Arc<Scope>,
    /// Relative to the scope; empty for the argument itself.
    pub rel: Vec<u8>,
    pub kind: Kind,
    /// The index has the current contents.
    pub indexed: Option<(Arc<Index>, u32)>,
    /// They can be older than the file: see `stale`.
    unsure: bool,
}

impl Entry {
    /// The path to print.
    pub fn display(&self) -> Vec<u8> {
        if self.rel.is_empty() {
            return self.scope.prefix.clone();
        }
        let slash = if self.scope.prefix.is_empty() || self.scope.prefix.ends_with(b"/") { &b""[..] } else { b"/" };
        [&self.scope.prefix, slash, &self.rel].concat()
    }
    pub fn abs(&self) -> PathBuf {
        join(&self.scope.abs, &self.rel)
    }
    /// Whether the index has other contents than the disk. To ask before anything from them is shown.
    pub fn stale(&self) -> bool {
        self.unsure && self.indexed.as_ref().is_some_and(|(index, i)| index.stale(*i as usize))
    }
    /// The same file, to be read from the disk.
    pub fn on_disk(&self) -> Entry {
        Entry { scope: self.scope.clone(), rel: self.rel.clone(), kind: self.kind, indexed: None, unsure: false }
    }
    /// Named as an argument, not found below one.
    pub fn explicit(&self) -> bool {
        self.rel.is_empty()
    }
}

/// The filters of a command.
#[derive(Clone)]
pub struct Filter {
    pub hidden: bool,
    /// Also files that the ignore rules leave out: never answered by the index.
    pub no_ignore: bool,
    /// Also `.git`.
    pub git_dir: bool,
    pub max_depth: Option<usize>,
    pub overrides: Override,
    pub types: Types,
    /// `grep --include`, `--exclude`, and `--exclude-dir`: globs on names.
    pub include: GlobSet,
    pub exclude: GlobSet,
    pub exclude_dir: GlobSet,
}

impl Default for Filter {
    fn default() -> Self {
        Filter {
            hidden: false,
            no_ignore: false,
            git_dir: false,
            max_depth: None,
            overrides: Override::empty(),
            types: Types::empty(),
            include: GlobSet::empty(),
            exclude: GlobSet::empty(),
            exclude_dir: GlobSet::empty(),
        }
    }
}

impl Filter {
    /// Whether an entry that the ignore files keep passes the other rules, in
    /// ripgrep's order: globs, types, hidden names. `shown` is for a hidden
    /// name that an ignore file wants. Unlike in ripgrep, a glob does not bring
    /// back an ignored file.
    fn keep(&self, scope: &Path, rel: &[u8], dir: bool, shown: bool) -> bool {
        if self.max_depth.is_some_and(|max| rel.iter().filter(|b| **b == b'/').count() >= max) {
            return false;
        }
        let name = rel.rsplit(|b| *b == b'/').next().unwrap_or(rel);
        if !self.keep_name(name, dir) {
            return false;
        }
        let mut whitelisted = shown;
        let mut by_glob = false;
        if !self.overrides.is_empty() {
            let m = self.overrides.matched(join(scope, rel), dir);
            if m.is_ignore() {
                return false;
            }
            by_glob = m.is_whitelist();
        }
        if !by_glob && !self.types.is_empty() {
            let m = self.types.matched(bytes_path(rel), dir);
            if m.is_ignore() {
                return false;
            }
            whitelisted |= m.is_whitelist();
        }
        self.hidden || by_glob || whitelisted || !name.starts_with(b".")
    }

    fn keep_name(&self, name: &[u8], dir: bool) -> bool {
        if dir {
            return self.exclude_dir.is_empty() || !self.exclude_dir.is_match(bytes_path(name));
        }
        (self.include.is_empty() || self.include.is_match(bytes_path(name)))
            && (self.exclude.is_empty() || !self.exclude.is_match(bytes_path(name)))
    }
}

/// Which kinds of entries a command wants, and what the contents must have.
pub struct Want<'a> {
    pub query: &'a Query,
    pub dirs: bool,
    pub links: bool,
    /// Binary files are searched whole, so the query cannot leave one out.
    pub text: bool,
}

/// The entries for path arguments, in the order of the arguments; `None` is
/// the working directory. A path that does not exist is reported through
/// `error`.
pub fn select(
    cx: &Context,
    paths: &[OsString],
    filter: &Filter,
    want: &Want,
    error: &mut dyn FnMut(&OsStr, std::io::Error),
) -> Vec<Entry> {
    let mut out = Vec::new();
    if paths.is_empty() {
        below(cx, Arc::new(Scope { abs: cx.cwd.clone(), prefix: vec![] }), filter, want, &mut out);
    }
    for arg in paths {
        let path = cx.cwd.join(arg);
        match fs::metadata(&path) {
            Err(e) => error(arg, e),
            Ok(meta) if meta.is_dir() => match real_path(&path) {
                Ok(abs) => below(cx, Arc::new(Scope { abs, prefix: path_bytes(Path::new(arg)) }), filter, want, &mut out),
                Err(e) => error(arg, e),
            },
            Ok(_) => {
                let scope = Arc::new(Scope { abs: path, prefix: path_bytes(Path::new(arg)) });
                out.push(Entry { scope, rel: vec![], kind: Kind::File, indexed: None, unsure: false });
            }
        }
    }
    out
}

/// The path without links and `..`, so that it can be compared with others.
pub fn real_path(path: &Path) -> std::io::Result<PathBuf> {
    if cfg!(windows) {
        // `canonicalize` gives `\\?\` paths there, which nothing else uses.
        // `absolute` keeps a separator at the end; the components do not, and
        // one repository must have one path.
        std::path::absolute(path).map(|p| p.components().collect())
    } else {
        fs::canonicalize(path)
    }
}

fn below(cx: &Context, scope: Arc<Scope>, filter: &Filter, want: &Want, out: &mut Vec<Entry>) {
    if want.dirs {
        out.push(Entry { scope: scope.clone(), rel: vec![], kind: Kind::Dir, indexed: None, unsure: false });
    }
    if filter.max_depth == Some(0) {
        return;
    }
    let first = out.len();
    if filter.no_ignore || !from_index(cx, &scope, filter, want, out) {
        out.truncate(first);
        from_disk(&scope, filter, want, out);
    }
}

impl Want<'_> {
    fn takes(&self, kind: Kind) -> bool {
        match kind {
            Kind::File => true,
            Kind::Link => self.links,
            // Who asks for directories only lists names.
            Kind::Dir | Kind::Special => self.dirs,
        }
    }
}

/// Of a file of the index, by its flags.
fn kind(flags: u32) -> Kind {
    match flags & (LINK | SPECIAL) {
        0 => Kind::File,
        LINK => Kind::Link,
        _ => Kind::Special,
    }
}

/// Whether the index could answer.
fn from_index(cx: &Context, scope: &Arc<Scope>, filter: &Filter, want: &Want, out: &mut Vec<Entry>) -> bool {
    let Some(root) = git_root(&scope.abs) else { return false };
    let Ok(dir) = scope.abs.strip_prefix(root).map(path_bytes) else { return false };
    let look = if matches!(want.query, Query::All) { Look::Names } else { Look::Shown };
    let Some(snapshot) = cx.snapshot(root, &dir, look) else { return false };
    let Snapshot { index, changes } = &*snapshot;
    let m = &index.manifest;
    // Ignored, new, or inside `.git`: the disk knows.
    let Some(top) = m.find_dir(&dir) else { return false };
    if changes.dirs_gone.contains(&(top as u32)) {
        return false;
    }

    let cut = if dir.is_empty() { 0 } else { dir.len() + 1 };
    // Whether a directory is kept, decided from the scope down, once each.
    let mut known: Vec<Option<bool>> = vec![None; m.dirs];
    known[top] = Some(true);
    fn keep_dir(i: usize, known: &mut [Option<bool>], one: &dyn Fn(usize) -> bool, parent: &dyn Fn(usize) -> usize) -> bool {
        if let Some(k) = known[i] {
            return k;
        }
        let up = parent(i);
        let k = up != i && keep_dir(up, known, one, parent) && one(i);
        known[i] = Some(k);
        k
    }
    let one = |i: usize| filter.keep(&scope.abs, &m.dir_path(i)[cut..], true, m.dir_shown(i));
    let parent = |i: usize| m.dir_parent(i);
    let keep_new = |rel: &[u8]| {
        let dirs = rel.iter().enumerate().filter(|(_, b)| **b == b'/').map(|(i, _)| &rel[..i]);
        // Its directories may be new too.
        dirs.into_iter().all(|d| {
            let path = if dir.is_empty() { d.to_vec() } else { [&dir[..], b"/", d].concat() };
            let new = || changes.dirs_added.iter().any(|a| a.0 == path && a.1 & SHOWN != 0);
            filter.keep(&scope.abs, d, true, m.find_dir(&path).map_or_else(new, |i| m.dir_shown(i)))
        })
    };
    let start = out.len();

    let range = m.files_below(&dir);
    // The candidate chunks of each shard.
    let shards: Vec<_> = (0..m.shards)
        .into_par_iter()
        .map(|s| {
            let first = if s == 0 { 0 } else { m.shard(s - 1).end_chunk as usize };
            let chunks = first..m.shard(s).end_chunk as usize;
            let files = |c: usize| if c == 0 { 0 } else { m.chunk_end(c - 1) };
            if files(chunks.end) <= range.start || files(chunks.start) >= range.end {
                return vec![];
            }
            let bits = index.shards[s].candidates(want.query, chunks.len());
            chunks.filter(|c| bits.get(c - first)).collect()
        })
        .collect();
    let mut path = Vec::new();
    let mut add = |i: usize, out: &mut Vec<Entry>, on_disk: bool| {
        let kind = kind(m.flags(i));
        if !want.takes(kind) {
            return;
        }
        if !keep_dir(m.file_dir(i), &mut known, &one, &parent) {
            return;
        }
        m.write_path(i, &mut path);
        if filter.keep(&scope.abs, &path[cut..], false, m.flags(i) & SHOWN != 0) {
            let indexed = (!on_disk).then(|| (index.clone(), i as u32));
            out.push(Entry { scope: scope.clone(), rel: path[cut..].to_vec(), kind, indexed, unsure: changes.by_journal });
        }
    };
    let apart = if want.text { LIVE | BINARY } else { LIVE };
    let is_changed = |i: usize| !changes.files.is_empty() && changes.files.contains_key(&(i as u32));
    for c in shards.into_iter().flatten() {
        let files = if c == 0 { 0 } else { m.chunk_end(c - 1) }..m.chunk_end(c);
        for i in files.start.max(range.start)..files.end.min(range.end) {
            if m.flags(i) & apart == 0 && !is_changed(i) {
                add(i, out, false);
            }
        }
    }
    let in_order = out.len();
    let binary = if want.text { &index.binary[..] } else { &[] };
    for i in index.live.iter().chain(binary).map(|i| *i as usize).filter(|i| range.contains(i) && !is_changed(*i)) {
        add(i, out, true);
    }
    for i in changes.files.iter().filter(|(_, s)| s.is_some()).map(|(i, _)| *i as usize).filter(|i| range.contains(i)) {
        add(i, out, true);
    }
    let inside = |p: &[u8]| cut == 0 || (p.starts_with(&dir) && p.get(dir.len()) == Some(&b'/'));
    for (path, _, flags) in changes.added.iter().filter(|a| inside(&a.0)) {
        let rel = &path[cut..];
        let kind = kind(*flags);
        if want.takes(kind) && keep_new(rel) && filter.keep(&scope.abs, rel, false, flags & SHOWN != 0) {
            out.push(Entry { scope: scope.clone(), rel: rel.to_vec(), kind, indexed: None, unsure: false });
        }
    }
    if want.dirs {
        let gone: std::collections::HashSet<_> = changes.dirs_gone.iter().map(|i| *i as usize).collect();
        let mut dir_entry = |rel: &[u8]| {
            out.push(Entry { scope: scope.clone(), rel: rel.to_vec(), kind: Kind::Dir, indexed: None, unsure: false });
        };
        for i in m.dirs_below(&dir).filter(|i| !gone.contains(i)) {
            if keep_dir(i, &mut known, &one, &parent) {
                dir_entry(&m.dir_path(i)[cut..]);
            }
        }
        for (path, flags) in changes.dirs_added.iter().filter(|d| inside(&d.0)) {
            let rel = &path[cut..];
            if keep_new(rel) && filter.keep(&scope.abs, rel, true, flags & SHOWN != 0) {
                dir_entry(rel);
            }
        }
    }
    if out.len() > in_order {
        out[start..].par_sort_by(|a, b| order(&a.rel, &b.rel));
    }
    true
}

fn from_disk(scope: &Arc<Scope>, filter: &Filter, want: &Want, out: &mut Vec<Entry>) {
    let mut b = WalkBuilder::new(&scope.abs);
    b.standard_filters(!filter.no_ignore)
        .add_custom_ignore_filename(if filter.no_ignore { ".redvig-no-ignore-file" } else { ".rgignore" })
        .hidden(false)
        .max_depth(filter.max_depth);
    let (rules, top) = (filter.clone(), scope.abs.clone());
    let shown = Mutex::new(Shown::new(&scope.abs));
    b.filter_entry(move |e| {
        if e.depth() == 0 {
            return true;
        }
        if !rules.git_dir && e.file_name() == ".git" {
            return false;
        }
        let Ok(rel) = e.path().strip_prefix(&top) else { return false };
        let (rel, dir) = (path_bytes(rel), e.file_type().is_some_and(|t| t.is_dir()));
        let hidden = path_bytes(Path::new(e.file_name())).starts_with(b".");
        let shown = hidden && !rules.no_ignore && shown.lock().unwrap_or_else(|e| e.into_inner()).flag(&rel, dir) != 0;
        rules.keep(&top, &rel, dir, shown)
    });
    let found = Mutex::new(Vec::new());
    b.build_parallel().run(|| {
        Box::new(|entry| {
            let Ok(entry) = entry else { return WalkState::Continue };
            let Some(t) = entry.file_type().filter(|_| entry.depth() > 0) else { return WalkState::Continue };
            let kind = if t.is_dir() {
                Kind::Dir
            } else if t.is_symlink() {
                Kind::Link
            } else if t.is_file() {
                Kind::File
            } else {
                Kind::Special
            };
            if want.takes(kind) && let Ok(rel) = entry.path().strip_prefix(&scope.abs) {
                let entry = Entry { scope: scope.clone(), rel: path_bytes(rel), kind, indexed: None, unsure: false };
                found.lock().unwrap_or_else(|e| e.into_inner()).push(entry);
            }
            WalkState::Continue
        })
    });
    let mut found = found.into_inner().unwrap_or_else(|e| e.into_inner());
    found.par_sort_by(|a, b| order(&a.rel, &b.rel));
    out.append(&mut found);
}
