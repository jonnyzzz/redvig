//! The symbol index (specs/cli/symbols.md): the package, the imports, the
//! declarations, and the references of every source file, read with tree-sitter.
//!
//! One table for each text shard, beside it and with its number. The first
//! symbol query writes them. Files that differ from the index are parsed by each
//! query, into a table of the same form in memory.

mod branches;
pub mod extract;
mod kernel;
pub mod languages;
pub mod packages;
pub mod shape;
pub mod table;

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use rayon::prelude::*;

use crate::index::manifest::{LINK, LIVE};
use crate::index::{self, Index, Snapshot, join, new_id, shard_files};
use extract::{Extractor, MAX_SIZE, Parsed};
use languages::{Imports, LANGUAGES};
use packages::{Naming, Package, Packages};
use table::{Builder, DeclRecord, Table};

/// Whether the work is not wanted any more.
pub type Stop<'a> = &'a (dyn Fn() -> bool + Sync);

enum Source {
    /// A shard, and its first file.
    Index { index: Arc<Index>, shard: usize, first: usize },
    /// Path and contents.
    Disk(Vec<(Vec<u8>, Vec<u8>)>),
}

/// The symbols of a run of files, and those files.
pub struct Part {
    pub table: Arc<Table>,
    source: Source,
}

/// The symbols of a repository at one moment.
pub struct Symbols {
    pub parts: Vec<Part>,
    /// Files of the index that the disk part has, or that are gone.
    changed: HashSet<usize>,
    packages: Packages,
    /// Whether `counts` looks at the files (`Changes::by_journal`), those it looked at, and whether one was another.
    unsure: bool,
    looked: Mutex<HashSet<usize>>,
    stale: AtomicBool,
}

/// An older table, and for each file of the new one its number there when it is the same.
struct Base {
    table: Table,
    same: Vec<Option<usize>>,
}

impl Base {
    /// What the build of the index left beside a shard.
    fn open(index: &Index, shard: usize, files: usize) -> Option<Base> {
        let [table, same] = index.base_paths(shard);
        let table = Table::open(&table).ok()?;
        let same = fs::read(same).ok()?;
        let number = |n: &[u8]| Some(u32::from_le_bytes(n.try_into().ok()?) as usize).filter(|n| *n < table.files());
        let same: Vec<_> = same.chunks_exact(4).map(number).collect();
        (same.len() == files).then_some(Base { table, same })
    }
}

/// Parses files and writes their table; those that `base` has are copied. `None` when it was stopped.
fn table<'a>(files: &[(Option<usize>, &'a [u8], bool)], base: Option<&'a Base>, stop: Stop) -> Option<Vec<u8>> {
    let known = |i: usize| base.and_then(|b| b.same[i]);
    let parsed: Vec<Option<Parsed>> = files
        .par_iter()
        .enumerate()
        .with_max_len(16)
        .map_init(Extractor::default, |extractor, (i, (language, text, whole))| {
            if stop() || !whole || known(i).is_some() { None } else { extractor.parse((*language)?, text) }
        })
        .collect();
    if stop() {
        return None;
    }
    let mut b = Builder::<'a>::new();
    let refs = base.map(|b| b.table.refs_by_file()).unwrap_or_default();
    for (i, ((language, text, _), parsed)) in files.iter().zip(&parsed).enumerate() {
        match (base, known(i)) {
            (Some(base), Some(old)) => b.copy(&base.table, old, &refs[old]),
            _ => b.file(*language, text, parsed.as_ref()),
        }
    }
    if base.is_some_and(|b| b.table.damaged()) {
        return table(files, None, stop);
    }
    Some(b.encode())
}

fn stopped() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "cancelled")
}

/// The table of a shard, from its file or built now.
fn shard_table(index: &Index, shard: usize, stop: Stop) -> io::Result<Table> {
    let path = index.symbols_path(shard);
    if let Ok(t) = Table::open(&path) {
        return Ok(t);
    }
    let m = &index.manifest;
    let mut name = Vec::new();
    let files: Vec<_> = shard_files(index, shard)
        .map(|i| {
            m.write_path(i, &mut name);
            let text = if m.flags(i) & LINK == 0 && languages::is_source(&name) { index.content(i) } else { &[] };
            let language = if m.flags(i) & LINK == 0 { languages::of(&name, text) } else { None };
            (language, text, m.flags(i) & LIVE == 0)
        })
        .collect();
    let base = Base::open(index, shard, files.len());
    let bytes = table(&files, base.as_ref(), stop).ok_or_else(stopped)?;
    drop(base);
    // A symbol index that cannot be written costs time, not the answer.
    let tmp = path.with_extension(format!("{:016x}.symbols", new_id()));
    let written = fs::write(&tmp, &bytes).and_then(|()| fs::rename(&tmp, &path));
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    } else if !index.has_shard(shard) {
        // The index was renewed meanwhile, and its old files are deleted.
        let _ = fs::remove_file(&path);
    } else {
        index.base_paths(shard).iter().for_each(|p| drop(fs::remove_file(p)));
    }
    Table::open(&path).or_else(|_| Table::from_memory(bytes))
}

/// The tables of all shards of an index.
fn index_tables(index: &Arc<Index>, stop: Stop) -> io::Result<Vec<Arc<Table>>> {
    let mut known = index.symbols.lock().unwrap_or_else(|e| e.into_inner());
    let missing: Vec<usize> = (0..index.manifest.shards).filter(|s| !known.contains_key(s)).collect();
    let mut open = |all: Vec<(usize, io::Result<Table>)>| -> io::Result<()> {
        for (shard, table) in all {
            known.insert(shard, Arc::new(table?));
        }
        Ok(())
    };
    let ready: Vec<_> = missing.iter().map(|s| (*s, Table::open(&index.symbols_path(*s)))).filter(|t| t.1.is_ok()).collect();
    let absent: Vec<usize> = missing.into_iter().filter(|s| !ready.iter().any(|r| r.0 == *s)).collect();
    open(ready)?;
    if !absent.is_empty() {
        // Without the lock the work is done twice, and the result is the same.
        let _lock = index.lock_symbols();
        open(absent.into_par_iter().with_max_len(1).map(|s| (s, shard_table(index, s, stop))).collect())?;
        index.drop_old_symbols();
    }
    Ok((0..index.manifest.shards).filter_map(|s| known.get(&s).cloned()).collect())
}

/// The tables that are there now, for `index status`: none is built.
pub fn built(index: &Index) -> Vec<Table> {
    (0..index.manifest.shards).filter_map(|s| Table::open(&index.symbols_path(s)).ok()).collect()
}

/// The declarations of a file from the index, when that has these very contents: `text` need not be parsed again. The
/// beginning of a declaration is that of its name here, since a table does not have its annotations.
pub fn stored(home: &Path, root: &Path, path: &[u8], text: &[u8]) -> Option<(usize, Parsed)> {
    let file = index::Stored::open(home, root, path).filter(|f| f.content() == text)?;
    let table = Table::open(&file.symbols).ok().filter(|t| file.number < t.files())?;
    let record = table.file(file.number);
    let language = record.language.filter(|_| record.flags & table::LEFT_OUT == 0)?;
    let first = record.decls.start;
    let decls = record.decls.clone().map(|i| {
        let d = table.decl(i);
        // The table has the type instead of the declaration around it. A method of Go has none around it.
        if d.owner.is_some() && LANGUAGES[language].name != "go" {
            return None;
        }
        let name = d.name_start..d.name_start + table.name(d.name as usize).len();
        let parent = match d.parent {
            Some(p) => p.checked_sub(first)? as u32,
            None => table::NONE,
        };
        let fits = name.end <= text.len() && d.end <= text.len() && d.signature.0 <= d.signature.1 && d.signature.1 <= text.len();
        fits.then(|| extract::Decl { range: name.start..d.end, name, kind: d.kind, flags: d.flags, parent, owner: None, signature: d.signature.0..d.signature.1 })
    });
    let decls = decls.collect::<Option<Vec<_>>>()?;
    let package = match table.package(&record) {
        // Only its text counts, and it is in the file.
        Some(p) => Some(text.windows(p.len().max(1)).position(|w| w == p).map(|i| i..i + p.len())?),
        None => None,
    };
    let parsed = Parsed { package, decls, partial: record.flags & table::PARTIAL != 0, ..Parsed::default() };
    (!table.damaged()).then_some((language, parsed))
}

/// Reads files from the disk into a part of their own. One that is gone by now
/// is left out.
fn disk_part(root: &Path, paths: Vec<(Vec<u8>, u64)>, stop: Stop) -> io::Result<Option<Part>> {
    let files: Vec<(Vec<u8>, Vec<u8>, bool)> = paths
        .into_par_iter()
        .filter_map(|(path, size)| {
            if !languages::is_source(&path) {
                return None;
            }
            let small = size <= MAX_SIZE as u64;
            let text = if !small || stop() { Vec::new() } else { index::read_regular(&join(root, &path)).ok()? };
            Some((path, text, small))
        })
        .collect();
    if files.is_empty() {
        return Ok(None);
    }
    let all: Vec<_> = files.iter().map(|(path, text, small)| (languages::of(path, text), &text[..], *small)).collect();
    let table = Arc::new(Table::from_memory(table(&all, None, stop).ok_or_else(stopped)?)?);
    let files = files.into_iter().map(|(path, text, _)| (path, text)).collect();
    Ok(Some(Part { table, source: Source::Disk(files) }))
}

impl Symbols {
    /// The symbols below `root`: from the index and what differs from it, or all
    /// from the disk. Both give the same.
    pub fn open(root: &Path, snapshot: Option<&Snapshot>, stop: Stop) -> io::Result<Symbols> {
        let Some(Snapshot { index, changes }) = snapshot else {
            let files = index::walk(root, root).files.into_iter().filter(|f| f.2 & LINK == 0);
            let part = disk_part(root, files.map(|(path, stat, _)| (path, stat.size)).collect(), stop)?;
            return Ok(Symbols { parts: part.into_iter().collect(), changed: HashSet::new(), packages: Packages::new(root), unsure: false, looked: Mutex::default(), stale: AtomicBool::new(false) });
        };
        let m = &index.manifest;
        let mut changed: HashSet<usize> = changes.files.keys().map(|i| *i as usize).collect();
        // It could not be read when the index was built.
        changed.extend(index.live.iter().map(|i| *i as usize));
        let still = changed.iter().filter(|i| m.flags(**i) & LINK == 0).filter_map(|i| match changes.files.get(&(*i as u32)) {
            Some(stat) => stat.map(|s| (m.path(*i), s.size)),
            None => Some((m.path(*i), m.stat(*i).size)),
        });
        let added = changes.added.iter().filter(|a| a.2 & LINK == 0).map(|a| (a.0.clone(), a.1.size));
        let fresh = disk_part(root, still.chain(added).collect(), stop)?;
        let mut parts = Vec::new();
        for (shard, table) in index_tables(index, stop)?.into_iter().enumerate() {
            let run = shard_files(index, shard);
            if table.files() != run.len() {
                table.mark_damaged();
            }
            parts.push(Part { table, source: Source::Index { index: index.clone(), shard, first: run.start } });
        }
        parts.extend(fresh);
        let unsure = changes.by_journal;
        Ok(Symbols { parts, changed, packages: Packages::new(root), unsure, looked: Mutex::default(), stale: AtomicBool::new(false) })
    }

    /// Whether a file of the index had something that cannot be: an answer made
    /// from it is wrong.
    pub fn damaged(&self) -> bool {
        self.parts.iter().any(|p| p.table.damaged())
    }

    /// Deletes the damaged files, so that the next query builds them again.
    pub fn repair(self) {
        for part in self.parts {
            if let (true, Source::Index { index, shard, .. }) = (part.table.damaged(), &part.source) {
                index.symbols.lock().unwrap_or_else(|e| e.into_inner()).remove(shard);
                let path = index.symbols_path(*shard);
                // Windows does not delete a mapped file.
                drop(part.table);
                let _ = fs::remove_file(path);
            }
        }
    }

    /// The files that count: number of the part, and of the file in it.
    pub fn files(&self) -> impl Iterator<Item = (usize, usize)> {
        let all = self.parts.iter().enumerate().flat_map(|(p, part)| (0..part.table.files()).map(move |f| (p, f)));
        all.filter(|(p, f)| self.unchanged(*p, *f))
    }

    /// The package of a file; `None` for one that is no source file.
    pub fn package(&self, part: usize, file: usize) -> Option<Package> {
        let part = &self.parts[part];
        let record = part.table.file(file);
        let naming = LANGUAGES[record.language?].naming;
        let path = if naming == Naming::Source { Vec::new() } else { part.path(file) };
        Some(self.packages.of(naming, &path, part.table.package(&record)))
    }

    /// The package of a file by its path, where the file itself does not name it.
    pub fn package_at(&self, language: usize, path: &[u8]) -> Package {
        self.packages.of(LANGUAGES[language].naming, path, None)
    }

    /// The npm package of a file, and the path of the file in it.
    pub fn npm(&self, path: &[u8]) -> Option<(String, Vec<u8>)> {
        self.packages.npm(path)
    }

    /// Whether an answer was made from a file that is gone or changed: it must be made again, with `Look::All`.
    pub fn stale(&self) -> bool {
        self.stale.load(Ordering::Relaxed)
    }

    /// Whether a file of a part, which is about to be shown, is as it is on the disk.
    pub fn counts(&self, part: usize, file: usize) -> bool {
        if !self.unchanged(part, file) {
            return false;
        }
        if let (true, Source::Index { index, first, .. }) = (self.unsure, &self.parts[part].source)
            && self.looked.lock().unwrap_or_else(|e| e.into_inner()).insert(first + file)
            && index.stale(first + file)
        {
            self.stale.store(true, Ordering::Relaxed);
        }
        true
    }

    fn unchanged(&self, part: usize, file: usize) -> bool {
        match &self.parts[part].source {
            Source::Index { first, .. } => self.changed.is_empty() || !self.changed.contains(&(first + file)),
            Source::Disk(_) => true,
        }
    }
}

impl Part {
    /// The path of a file, relative to the root.
    pub fn path(&self, file: usize) -> Vec<u8> {
        match &self.source {
            Source::Index { index, first, .. } if first + file < index.manifest.files => index.manifest.path(first + file),
            Source::Index { .. } => Vec::new(),
            Source::Disk(files) => files.get(file).map_or_else(Vec::new, |f| f.0.clone()),
        }
    }

    pub fn text(&self, file: usize) -> &[u8] {
        match &self.source {
            Source::Index { index, first, .. } if first + file < index.manifest.files => index.content(first + file),
            Source::Index { .. } => &[],
            Source::Disk(files) => files.get(file).map_or(&[], |f| &f.1),
        }
    }

    /// The name of a declaration with its types and, where a language has them, its package.
    pub fn qualified(&self, file: usize, decl: usize) -> Vec<u8> {
        let record = self.table.file(file);
        let mut out = match record.language.map(|l| LANGUAGES[l].imports) {
            Some(Imports::Packages) => self.table.package(&record).unwrap_or(b"").to_vec(),
            _ => Vec::new(),
        };
        for name in self.chain(&self.table.decl(decl)) {
            if !out.is_empty() {
                out.push(b'.');
            }
            out.extend_from_slice(name);
        }
        out
    }

    /// The names around a declaration, from the outside in, and its own.
    pub fn chain(&self, decl: &DeclRecord) -> Vec<&[u8]> {
        let mut out = vec![self.table.name(decl.name as usize)];
        let mut inner = *decl;
        while let Some(i) = inner.parent {
            inner = self.table.decl(i);
            out.push(self.table.name(inner.name as usize));
        }
        if let Some(owner) = inner.owner {
            out.extend(extract::names(self.table.name(owner)).into_iter().rev());
        }
        out.reverse();
        out
    }
}

