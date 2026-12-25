//! The repository index (specs/cli/search.md): contents and trigrams in
//! memory-mapped shards under `~/.redvig/index/`, and the check that keeps
//! every answer true to the files on disk.
//!
//! Each query compares the recorded state of every directory and file with the
//! disk. What changed is read from the disk instead of the index. When that is
//! much, the affected shards are written anew.

mod build;
pub mod manifest;
pub mod shard;
pub mod trigram;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use memmap2::Mmap;
use rayon::prelude::*;
use sha2::{Digest, Sha256};

pub use build::{Shown, new_id, shard_files, walk, walk_builder};
use manifest::{Manifest, Stat, order};
use shard::Shard;

use crate::symbols::table::Table;

/// More changes than this, in files, directories, or bytes, are written to the
/// index; fewer are read again by each query.
const MAX_CHANGES: usize = 256;
const MAX_CHANGED_BYTES: u64 = 16 * 1024 * 1024;

/// The extension of the files that hold symbols, and the lock for writing them.
const SYMBOLS: &str = "symbols";
const SYMBOLS_LOCK: &str = "symbols.lock";

/// Files that change which files belong to the tree.
const IGNORE_FILES: [&[u8]; 3] = [b".gitignore", b".ignore", b".rgignore"];

/// Maps a file of the index.
pub fn map(path: &Path) -> io::Result<Mmap> {
    let file = fs::File::open(path)?;
    // SAFETY: index files are written once under a new name and never changed,
    // only deleted, so the mapped bytes stay as they are. Source files, which
    // others do change, are never mapped.
    unsafe { Mmap::map(&file) }
}

/// The bytes of a path, with `/` separators.
pub fn path_bytes(path: &Path) -> Vec<u8> {
    #[cfg(unix)]
    return std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str()).to_vec();
    #[cfg(not(unix))]
    return path.to_string_lossy().replace('\\', "/").into_bytes();
}

pub fn bytes_path(bytes: &[u8]) -> PathBuf {
    #[cfg(unix)]
    return PathBuf::from(<std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(bytes));
    #[cfg(not(unix))]
    return PathBuf::from(String::from_utf8_lossy(bytes).into_owned());
}

/// Appends a relative path; an empty one changes nothing.
pub fn join(base: &Path, rel: &[u8]) -> PathBuf {
    if rel.is_empty() { base.to_path_buf() } else { base.join(bytes_path(rel)) }
}

/// The state of an entry. Never follows a link.
pub fn stat(meta: &fs::Metadata) -> Stat {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let ns = |s: i64, n: i64| s.wrapping_mul(1_000_000_000).wrapping_add(n);
        Stat {
            size: meta.size(),
            mtime: ns(meta.mtime(), meta.mtime_nsec()),
            ctime: ns(meta.ctime(), meta.ctime_nsec()),
            ino: meta.ino(),
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // 100 ns units since 1601, moved to 1970 for `is_racy`.
        let ns = |t: u64| (t as i64).wrapping_sub(116_444_736_000_000_000).wrapping_mul(100);
        Stat { size: meta.file_size(), mtime: ns(meta.last_write_time()), ctime: ns(meta.creation_time()), ino: 0 }
    }
}

/// Of an entry that is no directory: nothing for a regular file, `LINK`, or `LINK` and `SPECIAL`.
fn kind(meta: &fs::Metadata) -> u32 {
    match meta.file_type() {
        t if t.is_file() => 0,
        t if t.is_symlink() => manifest::LINK,
        _ => manifest::LINK | manifest::SPECIAL,
    }
}

/// Opens a file to read it, and nothing else: to open a pipe waits for a writer. Checked on the open file, since
/// another one can take its place at any moment.
pub fn open_regular(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::File::options();
    options.read(true);
    // O_NONBLOCK: a pipe opens at once. It changes nothing for a regular file.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, if cfg!(target_os = "macos") { 0x4 } else { 0o4000 });
    let file = options.open(path)?;
    if file.metadata()?.is_file() { Ok(file) } else { Err(io::Error::other("not a regular file")) }
}

/// The whole of a regular file.
pub fn read_regular(path: &Path) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    io::Read::read_to_end(&mut open_regular(path)?, &mut out)?;
    Ok(out)
}

/// The nearest directory above `path` that has a `.git`.
pub fn git_root(path: &Path) -> Option<&Path> {
    path.ancestors().find(|p| p.join(".git").exists())
}

pub struct Index {
    pub root: PathBuf,
    /// `~/.redvig/index/<name>-<hash>`.
    store: PathBuf,
    name: String,
    pub manifest: Manifest,
    pub shards: Vec<Arc<Shard>>,
    /// Files whose contents are not stored.
    pub live: Vec<u32>,
    /// Files stored up to their first NUL byte.
    pub binary: Vec<u32>,
    /// The symbols of each shard, once a symbol query needed them.
    pub symbols: Mutex<HashMap<usize, Arc<Table>>>,
}

/// How the disk differs from the index.
#[derive(Default)]
pub struct Changes {
    /// Files of the index: `None` when gone, else their new state.
    pub files: HashMap<u32, Option<Stat>>,
    /// Files the index does not have, sorted: path, state, and `LINK`, `SPECIAL`, and `SHOWN`.
    pub added: Vec<(Vec<u8>, Stat, u32)>,
    pub dirs_gone: HashSet<u32>,
    /// Path, and `SHOWN`.
    pub dirs_added: Vec<(Vec<u8>, u32)>,
    /// Directories that must be listed again by each query.
    dirs_changed: usize,
    /// The rules changed, so the set of files must be computed anew.
    rewalk: bool,
}

impl Changes {
    fn too_many(&self) -> bool {
        let files = self.files.len() + self.added.len();
        let bytes: u64 = self.files.values().flatten().chain(self.added.iter().map(|a| &a.1)).map(|s| s.size).sum();
        self.rewalk || files.max(self.dirs_changed) > MAX_CHANGES || bytes > MAX_CHANGED_BYTES
    }
}

/// An index and its differences from the disk at one moment.
pub struct Snapshot {
    pub index: Arc<Index>,
    pub changes: Changes,
}

impl Snapshot {
    /// The state of the repository at `root` now. `cached` is the index a
    /// long-lived process used last.
    pub fn take(home: &Path, root: &Path, cached: Option<Arc<Index>>) -> io::Result<Snapshot> {
        let store = store_dir(home, root);
        let current = |cached: &Option<Arc<Index>>| -> io::Result<Option<Arc<Index>>> {
            match (cached, fs::read_to_string(store.join("current"))) {
                (Some(i), Ok(name)) if i.name == name => Ok(Some(i.clone())),
                (_, Ok(name)) => Index::load(root, &store, name).map(|i| i.map(Arc::new)),
                (_, Err(e)) if e.kind() == io::ErrorKind::NotFound => Ok(None),
                (_, Err(e)) => Err(e),
            }
        };
        // A damaged index is replaced like a missing one.
        let index = current(&cached).ok().flatten();
        if let Some(index) = &index {
            let changes = index.changes();
            if !changes.too_many() {
                return Ok(Snapshot { index: index.clone(), changes });
            }
        }
        create_private(&home.join("index"))?;
        create_private(&store)?;
        let lock = open_lock(&store, "lock")?;
        lock.lock()?;
        // Another process may have done the work while this one waited.
        let newer = current(&index).ok().flatten();
        if let Some(newer) = newer.as_ref().filter(|n| index.as_ref().is_none_or(|i| i.name != n.name)) {
            let changes = newer.changes();
            if !changes.too_many() {
                return Ok(Snapshot { index: newer.clone(), changes });
            }
        }
        if newer.is_none() {
            fs::write(store.join("root"), path_bytes(root))?;
            sweep_gone(&home.join("index"));
        }
        let name = build::build(root, &store, newer.as_deref())?;
        let index = Index::load(root, &store, name)?
            .ok_or_else(|| io::Error::other("the index was replaced while it was read"))?;
        let changes = index.racy();
        Ok(Snapshot { index: Arc::new(index), changes })
    }
}

fn open_lock(store: &Path, name: &str) -> io::Result<fs::File> {
    fs::File::options().create(true).truncate(false).write(true).open(store.join(name))
}

/// The index holds the sources of private repositories: for their owner only.
fn create_private(dir: &Path) -> io::Result<()> {
    let mut b = fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(dir)
}

/// Deletes the indexes of repositories that are gone.
fn sweep_gone(indexes: &Path) {
    for entry in fs::read_dir(indexes).into_iter().flatten().flatten() {
        let gone = |root: Vec<u8>| fs::symlink_metadata(bytes_path(&root)).is_err_and(|e| e.kind() == io::ErrorKind::NotFound);
        if fs::read(entry.path().join("root")).is_ok_and(gone) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

fn store_dir(home: &Path, root: &Path) -> PathBuf {
    let hash: String = Sha256::digest(path_bytes(root)).iter().take(6).map(|b| format!("{b:02x}")).collect();
    let name = root.file_name().map_or_else(|| "root".into(), |n| n.to_string_lossy().into_owned());
    home.join("index").join(format!("{name}-{hash}"))
}

/// Deletes the index of a repository. Returns whether there was one. A build that
/// runs now ends first. The lock files stay: a new one would not exclude a
/// process that waits for the old one.
pub fn clear(home: &Path, root: &Path) -> io::Result<bool> {
    let store = store_dir(home, root);
    let lock = match fs::File::options().write(true).open(store.join("lock")) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        lock => lock?,
    };
    lock.lock()?;
    // Nothing to wait for where no symbols were ever built.
    let symbols = fs::File::options().write(true).open(store.join(SYMBOLS_LOCK)).ok();
    if let Some(symbols) = &symbols {
        symbols.lock()?;
    }
    // First, so that nobody opens an index of which a part is gone.
    let had = match fs::remove_file(store.join("current")) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        removed => removed.map(|()| true)?,
    };
    // `root` lets `sweep_gone` find what is left when the repository is gone.
    for entry in fs::read_dir(&store)? {
        let entry = entry?;
        if !["lock", SYMBOLS_LOCK, "root"].iter().any(|n| entry.file_name() == *n) {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(had)
}

/// What decides about ignored files outside the tree itself: the repository's
/// `info/exclude`, the user's global excludes, and ignore files above the root.
/// With them the `rules` in the tree that are ignored themselves.
fn signature(root: &Path, rules: &[Vec<u8>]) -> u64 {
    let git = root.join(".git");
    let mut files = vec![git.join("info/exclude"), root.join(".git")];
    // A worktree keeps `info/exclude` in the main repository.
    if let Ok(text) = fs::read_to_string(&git)
        && let Some(dir) = text.trim().strip_prefix("gitdir: ")
    {
        let dir = root.join(dir);
        let common = fs::read_to_string(dir.join("commondir")).map(|c| dir.join(c.trim())).unwrap_or(dir);
        files.push(common.join("info/exclude"));
    }
    files.extend(ignore::gitignore::gitconfig_excludes_path());
    for above in root.ancestors().skip(1) {
        files.extend([".ignore", ".rgignore"].map(|n| above.join(n)));
    }
    files.extend(rules.iter().map(|r| join(root, r)));
    let mut hash = Sha256::new();
    for f in files {
        hash.update(path_bytes(&f));
        // `.git` itself changes all the time; only its kind matters.
        match fs::metadata(&f) {
            Ok(m) if m.is_file() => {
                let s = stat(&m);
                hash.update([s.size, s.mtime as u64, s.ctime as u64].map(u64::to_le_bytes).concat());
            }
            Ok(_) => hash.update(b"dir"),
            Err(_) => hash.update(b"none"),
        }
    }
    u64::from_le_bytes(hash.finalize()[..8].try_into().unwrap_or_default())
}

impl Index {
    /// `None` when a newer index replaced this one while it was opened.
    fn load(root: &Path, store: &Path, name: String) -> io::Result<Option<Index>> {
        let open = || -> io::Result<Index> {
            let manifest = Manifest::open(&store.join(&name))?;
            let shards = (0..manifest.shards)
                .map(|i| Shard::open(&store.join(shard_name(manifest.shard(i).id))).map(Arc::new))
                .collect::<io::Result<Vec<_>>>()?;
            let with = |flag| (0..manifest.files).filter(|i| manifest.flags(*i) & flag != 0).map(|i| i as u32).collect();
            let (live, binary) = (with(manifest::LIVE), with(manifest::BINARY));
            let (root, store) = (root.to_path_buf(), store.to_path_buf());
            Ok(Index { root, store, name: name.clone(), manifest, shards, live, binary, symbols: Mutex::default() })
        };
        match open() {
            Ok(i) => Ok(Some(i)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => match fs::read_to_string(store.join("current")) {
                Ok(now) if now != name => Index::load(root, store, now),
                _ => Ok(None),
            },
            Err(e) => Err(e),
        }
    }

    /// The shard of a file.
    fn shard_of(&self, file: usize) -> usize {
        let m = &self.manifest;
        let find = |len: usize, end: &dyn Fn(usize) -> usize, x: usize| {
            let (mut lo, mut hi) = (0, len);
            while lo < hi {
                let mid = (lo + hi) / 2;
                if end(mid) <= x { lo = mid + 1 } else { hi = mid }
            }
            lo
        };
        let chunk = find(m.chunks, &|c| m.chunk_end(c), file);
        find(m.shards, &|s| m.shard(s).end_chunk as usize, chunk)
    }

    /// The stored contents of a file.
    pub fn content(&self, file: usize) -> &[u8] {
        let (offset, len) = self.manifest.stored(file);
        self.shards.get(self.shard_of(file)).map_or(&[], |s| s.content(offset, len))
    }

    /// The file with the symbols of a shard.
    pub fn symbols_path(&self, shard: usize) -> PathBuf {
        self.store.join(shard_name(self.manifest.shard(shard).id)).with_extension(SYMBOLS)
    }

    /// Whether a shard still belongs to the index on the disk.
    pub fn has_shard(&self, shard: usize) -> bool {
        self.store.join(shard_name(self.manifest.shard(shard).id)).exists()
    }

    /// One process at a time writes symbols. This is not the lock of the text
    /// index: a search never waits for a build of symbols.
    pub fn lock_symbols(&self) -> io::Result<fs::File> {
        let lock = open_lock(&self.store, SYMBOLS_LOCK)?;
        lock.lock()?;
        Ok(lock)
    }

    /// The bytes on disk of this index.
    pub fn disk_size(&self) -> u64 {
        let sizes = fs::read_dir(&self.store).into_iter().flatten().flatten();
        sizes.filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum()
    }

    /// Right after a build, only files that were being written are uncertain.
    fn racy(&self) -> Changes {
        let m = &self.manifest;
        let files = (0..m.files).filter(|i| m.flags(*i) & manifest::RACY != 0);
        Changes { files: files.map(|i| (i as u32, Some(m.stat(i)))).collect(), ..Default::default() }
    }

    /// Compares everything with the disk.
    fn changes(&self) -> Changes {
        let m = &self.manifest;
        if signature(&self.root, &m.rules()) != m.signature {
            return Changes { rewalk: true, ..Default::default() };
        }
        // Per entry: `None` as recorded, `Some(None)` gone, `Some(Some)` changed.
        let (dirs, files) = rayon::join(
            || {
                let check = |i: usize| match fs::symlink_metadata(join(&self.root, m.dir_path(i))) {
                    Ok(meta) if meta.is_dir() => {
                        let s = stat(&meta);
                        (m.dir_stat(i) != Some((s.mtime, s.ctime))).then_some((i, true))
                    }
                    _ => Some((i, false)),
                };
                (0..m.dirs).into_par_iter().with_min_len(64).filter_map(check).collect::<Vec<_>>()
            },
            || {
                let check = |buf: &mut Vec<u8>, i: usize| {
                    m.write_path(i, buf);
                    let flags = m.flags(i);
                    match fs::symlink_metadata(self.root.join(bytes_path(buf))) {
                        Ok(meta) if !meta.is_dir() && kind(&meta) == flags & (manifest::LINK | manifest::SPECIAL) => {
                            let s = stat(&meta);
                            (s != m.stat(i) || flags & manifest::RACY != 0).then_some((i as u32, Some(s)))
                        }
                        _ => Some((i as u32, None)),
                    }
                };
                (0..m.files).into_par_iter().with_min_len(64).map_init(Vec::new, check).flatten().collect::<Vec<_>>()
            },
        );
        let mut out = Changes { files: files.into_iter().collect(), ..Default::default() };
        out.rewalk = out.files.keys().any(|i| IGNORE_FILES.contains(&m.file_name(*i as usize)));
        dirs.iter().filter(|d| !d.1).for_each(|d| self.gone(d.0, &mut out));
        let changed: Vec<usize> = dirs.iter().filter(|d| d.1).map(|d| d.0).collect();
        out.dirs_changed = changed.len();
        if out.too_many() {
            return out;
        }
        // In the order of the paths, so that one that is gone comes before those in it.
        for i in changed {
            if !out.dirs_gone.contains(&(i as u32)) {
                self.list_again(i, &mut out);
            }
        }
        out.added.sort_by(|a, b| order(&a.0, &b.0));
        out.added.dedup_by(|a, b| a.0 == b.0);
        out.dirs_added.sort_by(|a, b| order(&a.0, &b.0));
        out.dirs_added.dedup();
        if out.added.len() + out.dirs_added.len() > 0 {
            let mut shown = Shown::new(&self.root);
            out.added.iter_mut().for_each(|a| a.2 |= shown.flag(&a.0, false));
            out.dirs_added.iter_mut().for_each(|d| d.1 |= shown.flag(&d.0, true));
        }
        out
    }

    /// Notes that a directory is gone with all that was in it. The disk can still have something at these paths: below a
    /// link that took its place, or where only the case of its name changed.
    fn gone(&self, dir: usize, out: &mut Changes) {
        let path = self.manifest.dir_path(dir);
        out.files.extend(self.manifest.files_below(path).map(|i| (i as u32, None)));
        let all = std::iter::once(dir).chain(self.manifest.dirs_below(path)).map(|i| i as u32);
        let new: Vec<u32> = all.filter(|i| !out.dirs_gone.contains(i)).collect();
        out.dirs_gone.extend(new);
    }

    /// Finds the new entries of a changed directory, and those that are gone.
    fn list_again(&self, dir: usize, out: &mut Changes) {
        let m = &self.manifest;
        let path = join(&self.root, m.dir_path(dir));
        // The listing leaves out an ignore file that is ignored.
        let known = m.rules();
        out.rewalk |= rules_in(&self.root, m.dir_path(dir)).iter().any(|r| m.find_file(r).is_none() && !known.contains(r));
        let mut listed: HashSet<Vec<u8>> = HashSet::new();
        let mut entries: Vec<_> = walk_builder(&path).max_depth(Some(1)).build().flatten().filter(|e| e.depth() > 0).collect();
        for entry in &entries {
            listed.extend(entry.path().file_name().map(|n| path_bytes(Path::new(n))));
        }
        // On a disk that ignores case, the old name of a file still leads to it.
        for i in m.files_below(m.dir_path(dir)).filter(|i| m.file_dir(*i) == dir && !listed.contains(m.file_name(*i))) {
            out.files.insert(i as u32, None);
        }
        let name = |i: usize| m.dir_path(i).rsplit(|b| *b == b'/').next().unwrap_or_default();
        for i in m.dirs_below(m.dir_path(dir)).filter(|i| m.dir_parent(*i) == dir && !listed.contains(name(*i))) {
            self.gone(i, out);
        }
        for entry in entries.drain(..) {
            let Ok(rel) = entry.path().strip_prefix(&self.root) else { continue };
            let rel = path_bytes(rel);
            if entry.file_type().is_some_and(|t| t.is_dir()) {
                // A directory that came back is still in the index.
                if m.find_dir(&rel).is_none() {
                    let new = build::walk(&self.root, entry.path());
                    out.rewalk |= new.files.iter().any(|f| is_ignore_file(&f.0));
                    out.added.extend(new.files.into_iter().map(|(p, s, flags)| (p, s, flags & (manifest::LINK | manifest::SPECIAL))));
                    out.dirs_added.extend(new.dirs.into_iter().map(|d| (d.0, 0)));
                }
            } else if m.find_file(&rel).is_none_or(|i| out.files.get(&(i as u32)) == Some(&None))
                && let Ok(meta) = entry.path().symlink_metadata()
            {
                out.rewalk |= is_ignore_file(&rel);
                out.added.push((rel, stat(&meta), kind(&meta)));
            }
        }
    }
}

/// The ignore files in a directory.
fn rules_in(root: &Path, dir: &[u8]) -> Vec<Vec<u8>> {
    let path = |name: &[u8]| if dir.is_empty() { name.to_vec() } else { [dir, b"/", name].concat() };
    IGNORE_FILES.map(path).into_iter().filter(|p| fs::metadata(join(root, p)).is_ok_and(|m| m.is_file())).collect()
}

fn is_ignore_file(path: &[u8]) -> bool {
    path.rsplit(|b| *b == b'/').next().is_some_and(|n| IGNORE_FILES.contains(&n))
}

fn shard_name(id: u64) -> String {
    format!("{id:016x}.shard")
}
