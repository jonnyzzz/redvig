//! Builds and renews an index: walks the tree, keeps the shards in which
//! nothing changed, and writes the others anew.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use ignore::{IncrementalIgnore, WalkBuilder, WalkState};
use rayon::prelude::*;

use super::manifest::{self, BINARY, Data, DirRecord, FileRecord, LINK, LIVE, RACY, SHOWN, SPECIAL, ShardRecord, Stat, order};
use super::shard::{Builder, CHUNK, SHARD, Trigrams};
use super::{BASE, Index, SYMBOLS, WORDS, bytes_path, join, kind, open_regular, path_bytes, rules_in, shard_name, signature, stat};

/// Larger files are searched on disk.
const MAX_STORED: u64 = 64 * 1024 * 1024;
const MAX_CHUNK_FILES: usize = 512;

/// A walk over the files that belong to a tree: ignore rules apply, hidden
/// files are included, `.git` is not.
pub fn walk_builder(path: &Path) -> WalkBuilder {
    let mut b = WalkBuilder::new(path);
    b.hidden(false).add_custom_ignore_filename(".rgignore").filter_entry(|e| e.file_name() != ".git" || e.depth() == 0);
    b
}

/// Path, state, and flags: `RACY`, and what `kind` gives.
type Found = (Vec<u8>, Stat, u32);

pub struct Walk {
    pub dirs: Vec<Found>,
    pub files: Vec<Found>,
}

/// Finds the hidden names that an ignore file explicitly wants.
pub struct Shown(Option<IncrementalIgnore>);

impl Shown {
    pub fn new(root: &Path) -> Shown {
        Shown(walk_builder(root).build_matchers().pop())
    }
    /// `SHOWN` or nothing, for a path relative to the root.
    pub fn flag(&mut self, rel: &[u8], dir: bool) -> u32 {
        let name = rel.rsplit(|b| *b == b'/').next().unwrap_or(rel);
        let shown = name.starts_with(b".") && self.0.as_mut().is_some_and(|m| m.matched(bytes_path(rel), dir).is_whitelist());
        if shown { SHOWN } else { 0 }
    }
}

/// Walks `from`; the paths are relative to `root`, sorted.
pub fn walk(root: &Path, from: &Path) -> Walk {
    let out = Mutex::new(Walk { dirs: Vec::new(), files: Vec::new() });
    walk_builder(from).build_parallel().run(|| {
        let mut local = Local(Walk { dirs: Vec::new(), files: Vec::new() }, &out);
        Box::new(move |entry| {
            // The state is taken before the contents are read, so a later
            // change cannot go unseen.
            if let Ok(entry) = entry
                && let Ok(rel) = entry.path().strip_prefix(root)
                && let Ok(meta) = fs::symlink_metadata(entry.path())
            {
                let (rel, s) = (path_bytes(rel), stat(&meta));
                let racy = if is_racy(&s) { RACY } else { 0 };
                if meta.is_dir() {
                    local.0.dirs.push((rel, s, racy));
                } else {
                    local.0.files.push((rel, s, racy | kind(&meta)));
                }
            }
            WalkState::Continue
        })
    });
    let mut w = out.into_inner().unwrap_or_else(|e| e.into_inner());
    w.dirs.par_sort_unstable_by(|a, b| order(&a.0, &b.0));
    w.files.par_sort_unstable_by(|a, b| order(&a.0, &b.0));
    w
}

/// Collects per thread; hands over when the thread ends.
struct Local<'a>(Walk, &'a Mutex<Walk>);

impl Drop for Local<'_> {
    fn drop(&mut self) {
        let mut all = self.1.lock().unwrap_or_else(|e| e.into_inner());
        all.dirs.append(&mut self.0.dirs);
        all.files.append(&mut self.0.files);
    }
}

/// Whether a change right after this moment could leave the same time stamps:
/// kernels stamp in ticks of some milliseconds, old file systems in seconds.
fn is_racy(s: &Stat) -> bool {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as i64);
    let last = s.mtime.max(s.ctime);
    let tick = if last % 1_000_000_000 == 0 { 2_000_000_000 } else { 20_000_000 };
    last > now - tick
}

/// The files of a new shard: an old one to keep, or a run to write.
enum Plan {
    Keep(usize),
    /// The files that a shard of another worktree has too, by their paths.
    Share(usize, std::ops::Range<usize>),
    /// The files, and the shard that had this range of paths.
    Write(Option<usize>, std::ops::Range<usize>),
}

/// Writes a new index into `store` and returns the name of its manifest. The
/// caller holds the lock. Without an old index, `like` is that of another
/// worktree: shards with the same files and contents are taken from it.
pub fn build(root: &Path, store: &Path, old: Option<&Index>, like: Option<&Index>) -> io::Result<String> {
    let before = signature(root, &[]);
    let Walk { mut dirs, mut files } = walk(root, root);
    let hidden = |path: &Vec<u8>| files.binary_search_by(|f| order(&f.0, path)).is_err();
    let rules: Vec<Vec<u8>> = dirs.par_iter().with_min_len(64).flat_map_iter(|d| rules_in(root, &d.0)).filter(hidden).collect();
    // A change during the walk must not be taken for the state that it saw.
    let recent = rules.iter().any(|r| fs::metadata(join(root, r)).is_ok_and(|m| is_racy(&stat(&m))));
    let signature = if recent { before } else { signature(root, &rules) };
    let mut shown = Shown::new(root);
    dirs.iter_mut().for_each(|d| d.2 |= shown.flag(&d.0, true));
    files.iter_mut().for_each(|f| f.2 |= shown.flag(&f.0, false));
    if dirs.is_empty() {
        return Err(io::Error::other(format!("cannot read {}", root.display())));
    }
    let dir_index = |path: &[u8], dirs: &[Found]| dirs.binary_search_by(|d| order(&d.0, path));
    // A file whose directory was not readable a moment ago: the next query lists it again.
    let parent = |path: &[u8]| path.iter().rposition(|b| *b == b'/').map_or(&b""[..], |i| &path[..i]).to_vec();
    let mut missing: Vec<_> = files.iter().map(|f| parent(&f.0)).filter(|p| dir_index(p, &dirs).is_err()).collect();
    missing.dedup();
    for path in missing {
        if let Err(at) = dir_index(&path, &dirs) {
            dirs.insert(at, (path, Stat::default(), RACY));
        }
    }

    let reuse = reusable(old, &files);
    let plans = if old.is_none() && let Some(like) = like { plan_like(like, &files) } else { plan(old, &files, &reuse) };
    let written: Vec<(ShardRecord, Vec<u32>, Vec<(u32, u64, u64)>)> = plans
        .par_iter()
        .with_max_len(1)
        .map(|plan| match (plan, old) {
            (Plan::Keep(s), Some(old)) => Ok(keep(old, *s)),
            (Plan::Keep(_), None) => Err(io::Error::other("nothing to keep")),
            (Plan::Share(s, range), _) => {
                let files = &files[range.clone()];
                let shared = like.and_then(|like| share(root, store, like, *s, files));
                shared.map_or_else(|| write(root, store, None, files, &reuse[range.clone()], like.map(|l| (l, *s))), Ok)
            }
            (Plan::Write(from, range), _) => {
                write(root, store, old, &files[range.clone()], &reuse[range.clone()], old.or(like).zip(*from))
            }
        })
        .collect::<io::Result<_>>()?;

    let mut records = Vec::with_capacity(files.len());
    let (mut chunks, mut shards) = (Vec::new(), Vec::new());
    let mut paths = files.iter();
    let mut last_dir: (Vec<u8>, u32) = (Vec::new(), 0);
    for (shard, ends, contents) in written {
        let first = records.len() as u32;
        chunks.extend(ends.iter().map(|e| first + e));
        shards.push(ShardRecord { id: shard.id, end_chunk: chunks.len() as u32 });
        for ((flags, offset, stored), (path, stat, found)) in contents.into_iter().zip(paths.by_ref()) {
            let dir = parent(path);
            if dir != last_dir.0 {
                let at = dir_index(&dir, &dirs).map_err(|_| io::Error::other("a file without a directory"))?;
                last_dir = (dir, at as u32);
            }
            let name = path[if last_dir.0.is_empty() { 0 } else { last_dir.0.len() + 1 }..].to_vec();
            let flags = flags & !(RACY | SHOWN) | found;
            records.push(FileRecord { dir: last_dir.1, name, flags, stat: *stat, offset, stored });
        }
    }
    let dir_records: Vec<DirRecord> = dirs
        .iter()
        .map(|(path, stat, flags)| DirRecord {
            path: path.clone(),
            parent: dir_index(&parent(path), &dirs).unwrap_or(0) as u32,
            flags: *flags,
            stat: *stat,
        })
        .collect();

    let name = format!("{:016x}.manifest", new_id());
    let data = Data { signature, dirs: &dir_records, files: &records, chunks: &chunks, shards: &shards, rules: &rules };
    fs::write(store.join(&name), manifest::encode(&data))?;
    let tmp = store.join("current.new");
    fs::write(&tmp, &name)?;
    fs::rename(&tmp, store.join("current"))?;
    sweep(store, &name, &shards);
    Ok(name)
}

/// For each file, its place in the old index if it is unchanged.
fn reusable(old: Option<&Index>, files: &[Found]) -> Vec<Option<u32>> {
    let Some(old) = old else { return vec![None; files.len()] };
    let m = &old.manifest;
    files
        .par_iter()
        .with_min_len(256)
        .map(|(path, stat, found)| {
            let i = m.find_file(path)?;
            let flags = m.flags(i);
            let same = flags & (RACY | LIVE) == 0 && m.stat(i) == *stat && (flags ^ found) & (LINK | SPECIAL) == 0;
            same.then_some(i as u32)
        })
        .collect()
}

/// Divides the files into shards. The old shards keep their range of paths, so
/// a change touches only its own shard.
fn plan(old: Option<&Index>, files: &[Found], reuse: &[Option<u32>]) -> Vec<Plan> {
    let mut plans = Vec::new();
    let Some(old) = old.filter(|o| o.manifest.shards > 0) else {
        split(files, None, 0..files.len(), &mut plans);
        return plans;
    };
    for (s, range) in ranges(old, files).into_iter().enumerate() {
        let run = shard_files(old, s);
        let same = range.len() == run.len() && reuse[range.clone()].iter().zip(run).all(|(r, i)| *r == Some(i as u32));
        if same && !range.is_empty() {
            plans.push(Plan::Keep(s));
        } else {
            split(files, Some(s), range, &mut plans);
        }
    }
    plans
}

/// Divides the files as the index of another worktree does.
fn plan_like(like: &Index, files: &[Found]) -> Vec<Plan> {
    let m = &like.manifest;
    let mut plans = Vec::new();
    if m.shards == 0 {
        split(files, None, 0..files.len(), &mut plans);
    }
    for (s, range) in ranges(like, files).into_iter().enumerate() {
        let run = shard_files(like, s);
        // The sizes tell most differences without reading anything.
        let same = |(f, i): (&Found, usize)| {
            (f.2 ^ m.flags(i)) & (LINK | SPECIAL) == 0 && (f.2 & LINK != 0 || f.1.size == m.stat(i).size) && m.path(i) == f.0
        };
        if !range.is_empty() && range.len() == run.len() && files[range.clone()].iter().zip(run).all(same) {
            plans.push(Plan::Share(s, range));
        } else {
            split(files, Some(s), range, &mut plans);
        }
    }
    plans
}

/// The files that belong into the range of paths of each shard of an index.
fn ranges(old: &Index, files: &[Found]) -> Vec<std::ops::Range<usize>> {
    let mut start = 0;
    let one = |s: usize| {
        let end = if s + 1 == old.manifest.shards {
            files.len()
        } else {
            let next = old.manifest.path(shard_files(old, s).end);
            start + files[start..].partition_point(|f| order(&f.0, &next).is_lt())
        };
        std::mem::replace(&mut start, end)..end
    };
    (0..old.manifest.shards).map(one).collect()
}

/// Divides new files by their size.
fn split(files: &[Found], from: Option<usize>, range: std::ops::Range<usize>, plans: &mut Vec<Plan>) {
    let (mut start, mut size) = (range.start, 0);
    for i in range.clone() {
        size += if files[i].1.size > MAX_STORED { 0 } else { files[i].1.size };
        if size >= SHARD {
            plans.push(Plan::Write(from, start..i + 1));
            (start, size) = (i + 1, 0);
        }
    }
    if start < range.end {
        plans.push(Plan::Write(from, start..range.end));
    }
}

/// Takes a shard of another worktree, with its symbols, when each file has the
/// same bytes here. A link: index files never change, and each index deletes its own name.
fn share(root: &Path, store: &Path, like: &Index, s: usize, files: &[Found]) -> Option<Written> {
    let m = &like.manifest;
    let mut content = Vec::new();
    for ((path, _, found), i) in files.iter().zip(shard_files(like, s)) {
        if found & LINK != 0 {
            continue;
        }
        content.clear();
        read(&join(root, path), &mut content).ok()?;
        let (len, binary) = stored(&content);
        if m.flags(i) & LIVE != 0 || m.flags(i) & BINARY != binary || content[..len] != *like.content(i) {
            return None;
        }
    }
    let id = new_id();
    let to = store.join(shard_name(id));
    fs::hard_link(like.shard_path(s), &to).ok()?;
    // Symbols that are not there yet are built when a query needs them.
    if fs::hard_link(like.symbols_path(s), to.with_extension(SYMBOLS)).is_err() {
        for (path, extension) in like.base_paths(s).iter().zip(BASE) {
            let _ = fs::hard_link(path, to.with_extension(extension));
        }
    }
    // The same for the weights; they do not depend on the symbols.
    let _ = fs::hard_link(like.words_path(s), to.with_extension(WORDS));
    let (_, ends, contents) = keep(like, s);
    Some((ShardRecord { id, end_chunk: 0 }, ends, contents))
}

/// Leaves the symbols of an older shard beside a new one, with the number there of each file that is the same. The
/// first query for symbols copies those, and parses only the others. Without this it parses all.
fn leave_base(store: &Path, id: u64, from: &Index, s: usize, files: &[Found], now: &[(u32, u64, u64)], content: &[u8]) {
    let m = &from.manifest;
    let run = shard_files(from, s);
    // The symbols of that shard, or what was left for it.
    let ready = from.symbols_path(s);
    let [base, same] = from.base_paths(s);
    let (table, numbers) = if ready.exists() { (ready, None) } else { (base, fs::read(same).ok()) };
    if !table.exists() {
        return;
    }
    let number = |((path, ..), (flags, offset, len)): (&Found, &(u32, u64, u64))| {
        let i = m.find_file(path).filter(|i| run.contains(i))?;
        let kinds = LINK | SPECIAL | LIVE | BINARY;
        let text = &content[*offset as usize..(*offset + *len) as usize];
        if flags & LIVE != 0 || (flags ^ m.flags(i)) & kinds != 0 || text != from.content(i) {
            return None;
        }
        let at = i - run.start;
        match &numbers {
            Some(n) => Some(u32::from_le_bytes(n.get(at * 4..at * 4 + 4)?.try_into().ok()?)),
            None => Some(at as u32),
        }
    };
    let numbers: Vec<u8> = files.iter().zip(now).flat_map(|f| number(f).unwrap_or(u32::MAX).to_le_bytes()).collect();
    let to = store.join(shard_name(id));
    // The numbers last: a table without them is not used.
    if fs::hard_link(table, to.with_extension(BASE[0])).is_ok() {
        let _ = fs::write(to.with_extension(BASE[1]), numbers);
    }
}

/// How much of a file is stored, and `BINARY` when that is only the part up to its first NUL byte.
fn stored(content: &[u8]) -> (usize, u32) {
    match content.iter().position(|c| *c == 0) {
        Some(nul) if utf16(content).is_none() => (nul + 1, BINARY),
        _ => (content.len(), 0),
    }
}

/// The files of an old shard.
pub fn shard_files(old: &Index, s: usize) -> std::ops::Range<usize> {
    let m = &old.manifest;
    let first_file = |chunk: usize| if chunk == 0 { 0 } else { m.chunk_end(chunk - 1) };
    let first = if s == 0 { 0 } else { m.shard(s - 1).end_chunk as usize };
    first_file(first)..first_file(m.shard(s).end_chunk as usize)
}

type Written = (ShardRecord, Vec<u32>, Vec<(u32, u64, u64)>);

fn keep(old: &Index, s: usize) -> Written {
    let m = &old.manifest;
    let run = shard_files(old, s);
    let first = if s == 0 { 0 } else { m.shard(s - 1).end_chunk as usize };
    let ends = (first..m.shard(s).end_chunk as usize).map(|c| (m.chunk_end(c) - run.start) as u32).collect();
    let contents = run.map(|i| (m.flags(i), m.stored(i).0, m.stored(i).1)).collect();
    (m.shard(s), ends, contents)
}

fn write(
    root: &Path,
    store: &Path,
    old: Option<&Index>,
    files: &[Found],
    reuse: &[Option<u32>],
    from: Option<(&Index, usize)>,
) -> io::Result<Written> {
    let mut b = Builder::default();
    let mut trigrams = Trigrams::new();
    let (mut ends, mut contents) = (Vec::new(), Vec::with_capacity(files.len()));
    let (mut chunk_start, mut chunk_files) = (0, 0);
    for (n, ((path, stat, found), reuse)) in files.iter().zip(reuse).enumerate() {
        let start = b.content.len();
        let mut flags = 0;
        if found & LINK != 0 {
            flags = LINK;
        } else if let (Some(i), Some(old)) = (reuse, old) {
            let i = *i as usize;
            flags = old.manifest.flags(i);
            b.content.extend_from_slice(old.content(i));
        } else if stat.size > MAX_STORED || read(&join(root, path), &mut b.content).is_err() {
            b.content.truncate(start);
            flags = LIVE;
        }
        if let Some(text) = utf16(&b.content[start..]) {
            trigrams.add(text.as_bytes());
        } else {
            if let Some(nul) = b.content[start..].iter().position(|c| *c == 0) {
                b.content.truncate(start + nul + 1);
                flags |= BINARY;
            }
            trigrams.add(&b.content[start..]);
        }
        contents.push((flags, start as u64, (b.content.len() - start) as u64));
        chunk_files += 1;
        if b.content.len() - chunk_start >= CHUNK || chunk_files == MAX_CHUNK_FILES || n + 1 == files.len() {
            let found = trigrams.take();
            b.chunk(ends.len() as u32, &found);
            ends.push(n as u32 + 1);
            (chunk_start, chunk_files) = (b.content.len(), 0);
        }
    }
    let id = new_id();
    // Before the old index is deleted, and before `write` takes the contents.
    if let Some((from, s)) = from {
        leave_base(store, id, from, s, files, &contents, &b.content);
    }
    b.write(&store.join(shard_name(id)))?;
    Ok((ShardRecord { id, end_chunk: 0 }, ends, contents))
}

fn read(path: &Path, to: &mut Vec<u8>) -> io::Result<()> {
    io::Read::read_to_end(&mut open_regular(path)?, to).map(|_| ())
}

/// The text of a file with a UTF-16 byte order mark; the searcher decodes such
/// files too.
fn utf16(content: &[u8]) -> Option<String> {
    let unit: fn([u8; 2]) -> u16 = match content {
        [0xff, 0xfe, ..] => u16::from_le_bytes,
        [0xfe, 0xff, ..] => u16::from_be_bytes,
        _ => return None,
    };
    let units = content[2..].chunks_exact(2).map(|c| unit([c[0], c[1]]));
    Some(char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect())
}

/// Deletes the files of older indexes. A process that still has one open keeps
/// its mapping; one that is about to open it starts again.
fn sweep(store: &Path, name: &str, shards: &[ShardRecord]) {
    let keep: std::collections::HashSet<PathBuf> = shards.iter().map(|s| bytes_path(shard_name(s.id).as_bytes())).collect();
    for entry in fs::read_dir(store).into_iter().flatten().flatten() {
        let file = PathBuf::from(entry.file_name());
        let ours = file.extension().is_some_and(|e| e == "shard" || e == "manifest" || e == SYMBOLS || e == WORDS || BASE.iter().any(|b| e == *b));
        if ours && !keep.contains(&file.with_extension("shard")) && file.as_os_str() != name {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// A file name no other build used.
pub fn new_id() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    std::collections::hash_map::RandomState::new().build_hasher().finish()
}
