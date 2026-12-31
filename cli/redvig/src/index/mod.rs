//! The repository index (specs/cli/search.md): contents and trigrams in
//! memory-mapped shards under `~/.redvig/index/`, and the check that keeps
//! every answer true to the files on disk.
//!
//! Each query compares the recorded state of every directory and file with the
//! disk. What changed is read from the disk instead of the index. When that is
//! much, the affected shards are written anew.

mod build;
#[cfg(target_os = "macos")]
mod journal;
pub mod manifest;
pub mod shard;
pub mod trigram;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
#[cfg(target_os = "macos")]
use std::time::{SystemTime, UNIX_EPOCH};

use memmap2::Mmap;
use rayon::prelude::*;
use sha2::{Digest, Sha256};

pub use build::{Shown, new_id, shard_files, walk, walk_builder};
use manifest::{Manifest, Stat, order};
use shard::Shard;

use crate::symbols::languages::FINGERPRINT;
use crate::symbols::table::Table;

/// More changes than this, in files, directories, or bytes, are written to the
/// index; fewer are read again by each query.
const MAX_CHANGES: usize = 256;
const MAX_CHANGED_BYTES: u64 = 16 * 1024 * 1024;

/// The extension of the files that hold symbols, and the lock for writing them.
const SYMBOLS: &str = "symbols";
/// Symbols of another redvig stay this long: an agent may still run it, and each would build them again in turn.
const OTHER_SYMBOLS: Duration = Duration::from_secs(3 * 24 * 3600);
/// An older table of symbols, and which of its files a new shard still has: see `build::leave_base`.
const BASE: [&str; 2] = ["base", "same"];
const SYMBOLS_LOCK: &str = "symbols.lock";

/// Files that change which files belong to the tree.
const IGNORE_FILES: [&[u8]; 3] = [b".gitignore", b".ignore", b".rgignore"];

/// The file with the symbols of a shard, for this version of the extractor: `<id>.<fingerprint>.symbols`.
fn symbols_file(shard: &Path) -> PathBuf {
    shard.with_extension(format!("{:016x}.{SYMBOLS}", *FINGERPRINT))
}

fn own_symbols(file: &Path) -> bool {
    file.file_stem().and_then(|s| Path::new(s).extension()).is_some_and(|e| *e == *format!("{:016x}", *FINGERPRINT))
}

fn recent(entry: &fs::DirEntry) -> bool {
    // A time in the future counts as recent.
    entry.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().map_or(true, |age| age < OTHER_SYMBOLS))
}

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

/// One file as the index has it, opened without the rest.
pub struct Stored {
    shard: Shard,
    at: (u64, u64),
    /// The file with the symbols of its shard, and its number there.
    pub symbols: PathBuf,
    pub number: usize,
}

impl Stored {
    /// `None` too when the index is being replaced. Nothing is compared with the disk: compare the contents.
    pub fn open(home: &Path, root: &Path, path: &[u8]) -> Option<Stored> {
        let store = store_dir(home, root);
        let manifest = Manifest::open(&store.join(fs::read_to_string(store.join("current")).ok()?)).ok()?;
        let file = manifest.find_file(path).filter(|f| manifest.flags(*f) & (manifest::LINK | manifest::LIVE | manifest::BINARY) == 0)?;
        let of = manifest.shard_of(file);
        let shard = store.join(shard_name(manifest.shard(of).id));
        let number = file.checked_sub(manifest.shard_files(of).start)?;
        Some(Stored { at: manifest.stored(file), symbols: symbols_file(&shard), number, shard: Shard::open(&shard).ok()? })
    }

    pub fn content(&self) -> &[u8] {
        self.shard.content(self.at.0, self.at.1)
    }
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
    dirs_changed: Vec<u32>,
    /// Files with more than one name: the journal can report a change under the other name.
    #[cfg(target_os = "macos")]
    linked: Vec<u32>,
    /// The rules changed, so the set of files must be computed anew.
    rewalk: bool,
    /// The journal said what to compare. It names a file that had two names by either of them, so a file can be gone or
    /// changed without a word: check those that an answer shows, with `Index::stale`.
    pub by_journal: bool,
}

/// How much of the disk an answer needs to be compared with. Each one covers those before it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Look {
    /// The caller checks each file that it shows.
    Shown,
    /// It shows names without looking at the files: all directories are compared, since one that lost an entry differs.
    Names,
    /// Everything, without the journal.
    All,
}

impl Changes {
    fn too_many(&self) -> bool {
        let files = self.files.len() + self.added.len();
        let bytes: u64 = self.files.values().flatten().chain(self.added.iter().map(|a| &a.1)).map(|s| s.size).sum();
        self.rewalk || files.max(self.dirs_changed.len()) > MAX_CHANGES || bytes > MAX_CHANGED_BYTES
    }
}

/// An index and its differences from the disk at one moment.
pub struct Snapshot {
    pub index: Arc<Index>,
    pub changes: Changes,
}

impl Snapshot {
    /// The state of the repository at `root` now. `cached` is the index a
    /// long-lived process used last. `within` is the directory that the caller
    /// asks about, empty for all: only its part of the changes is complete.
    pub fn take(home: &Path, root: &Path, within: &[u8], look: Look, cached: Option<Arc<Index>>) -> io::Result<Snapshot> {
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
            let changes = index.changes(within, look);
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
            let changes = newer.changes(within, look);
            if !changes.too_many() {
                return Ok(Snapshot { index: newer.clone(), changes });
            }
        }
        if newer.is_none() {
            fs::write(store.join("root"), path_bytes(root))?;
            sweep_gone(&home.join("index"));
        }
        let like = if newer.is_none() { other_worktree(&home.join("index"), &store, root) } else { None };
        let name = build::build(root, &store, newer.as_deref(), like.as_ref())?;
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

/// The index that was renewed last among those of the other worktrees of a repository.
fn other_worktree(indexes: &Path, store: &Path, root: &Path) -> Option<Index> {
    let ours = common_git_dir(root)?;
    let mut found: Vec<_> = fs::read_dir(indexes)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|other| other != store)
        .filter_map(|other| {
            let root = bytes_path(&fs::read(other.join("root")).ok()?);
            let current = other.join("current");
            let time = fs::metadata(&current).and_then(|m| m.modified()).ok()?;
            (common_git_dir(&root)? == ours).then_some((time, root, other))
        })
        .collect();
    found.sort_by_key(|f| std::cmp::Reverse(f.0));
    found.into_iter().find_map(|(_, root, other)| {
        let name = fs::read_to_string(other.join("current")).ok()?;
        Index::load(&root, &other, name).ok().flatten()
    })
}

/// The `.git` directory that all worktrees of a repository share.
fn common_git_dir(root: &Path) -> Option<PathBuf> {
    let git = root.join(".git");
    let dir = match fs::read_to_string(&git) {
        Ok(text) => {
            let dir = root.join(text.trim().strip_prefix("gitdir: ")?);
            let common = fs::read_to_string(dir.join("commondir")).ok()?;
            dir.join(common.trim())
        }
        Err(_) => git,
    };
    fs::canonicalize(dir).ok()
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

/// The journal answers in about 15 ms, whatever the size. To ask for the state of each file is as quick up to this size.
#[cfg(target_os = "macos")]
const JOURNAL_FILES: usize = 50_000;
/// Events of the whole system since the mark, until it is renewed. A mark of some minutes ago costs 0.1 to 0.3 s: the
/// journal then reads old events from the disk.
#[cfg(target_os = "macos")]
const JOURNAL_STEP: u64 = 2_000;
/// Up to this size, comparing all files takes less than a slow answer of the journal, so a query waits only `JOURNAL_SHORT`.
#[cfg(target_os = "macos")]
const JOURNAL_SHORT_FILES: usize = 150_000;
#[cfg(target_os = "macos")]
const JOURNAL_SHORT: Duration = Duration::from_millis(50);
/// After this many seconds, a query compares all files with the disk again.
#[cfg(target_os = "macos")]
const JOURNAL_TRUST: u64 = 600;

/// How an index differed from the disk at a moment of the journal.
#[cfg(target_os = "macos")]
struct Seen {
    index: String,
    moment: journal::Moment,
    /// When all files were compared, in seconds.
    compared: u64,
    /// By their number in the manifest, sorted.
    dirs: Vec<u32>,
    files: Vec<u32>,
}

#[cfg(target_os = "macos")]
impl Seen {
    const MAGIC: &str = "redvig-seen-1";

    fn fits(&self, now: &journal::Moment) -> bool {
        let time = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        self.moment.journal == now.journal
            && self.moment.root == now.root
            && self.moment.event <= now.event
            && time.checked_sub(self.compared).is_some_and(|age| age < JOURNAL_TRUST)
    }

    fn write(&self, path: &Path) -> io::Result<()> {
        let list = |v: &[u32]| v.iter().map(u32::to_string).collect::<Vec<_>>().join(" ");
        let j: String = self.moment.journal.iter().map(|b| format!("{b:02x}")).collect();
        let [dev, ino] = self.moment.root;
        let (event, compared) = (self.moment.event, self.compared);
        let text = format!(
            "{}\n{}\n{j}\n{dev} {ino} {event} {compared}\n{}\n{}\nend\n",
            Self::MAGIC, self.index, list(&self.dirs), list(&self.files)
        );
        let new = path.with_extension(format!("{}-{}", std::process::id(), new_id()));
        fs::write(&new, text)?;
        fs::rename(&new, path)
    }

    fn read(path: &Path) -> Option<Seen> {
        let text = fs::read_to_string(path).ok()?;
        let lines: Vec<&str> = text.split('\n').collect();
        let [Self::MAGIC, index, journal, numbers, dirs, files, "end", ""] = lines[..] else { return None };
        let mut id = [0; 16];
        for (i, b) in id.iter_mut().enumerate() {
            *b = u8::from_str_radix(journal.get(i * 2..i * 2 + 2)?, 16).ok()?;
        }
        let list = |s: &str| s.split_whitespace().map(|n| n.parse::<u32>().ok()).collect::<Option<Vec<_>>>();
        let numbers: Vec<u64> = numbers.split(' ').map(|n| n.parse().ok()).collect::<Option<_>>()?;
        let [dev, ino, event, compared] = numbers[..] else { return None };
        let moment = journal::Moment { journal: id, root: [dev, ino], event };
        Some(Seen { index: index.into(), moment, compared, dirs: list(dirs)?, files: list(files)? })
    }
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

    /// The stored contents of a file.
    pub fn content(&self, file: usize) -> &[u8] {
        let (offset, len) = self.manifest.stored(file);
        self.shards.get(self.manifest.shard_of(file)).map_or(&[], |s| s.content(offset, len))
    }

    fn shard_path(&self, shard: usize) -> PathBuf {
        self.store.join(shard_name(self.manifest.shard(shard).id))
    }

    /// The file with the symbols of a shard.
    pub fn symbols_path(&self, shard: usize) -> PathBuf {
        symbols_file(&self.shard_path(shard))
    }

    /// An older table and the numbers of the files in it, for a shard without symbols.
    pub fn base_paths(&self, shard: usize) -> [PathBuf; 2] {
        BASE.map(|e| self.shard_path(shard).with_extension(e))
    }

    /// Deletes the symbols that another redvig wrote some time ago.
    pub fn drop_old_symbols(&self) {
        for entry in fs::read_dir(&self.store).into_iter().flatten().flatten() {
            let file = PathBuf::from(entry.file_name());
            if file.extension().is_some_and(|e| e == SYMBOLS) && !own_symbols(&file) && !recent(&entry) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    /// Whether a shard still belongs to the index on the disk.
    pub fn has_shard(&self, shard: usize) -> bool {
        self.shard_path(shard).exists()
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

    /// Compares a directory and all below it with the disk; everything when it is empty.
    #[cfg_attr(not(target_os = "macos"), expect(unused_variables, reason = "only macOS has the journal"))]
    fn changes(&self, within: &[u8], look: Look) -> Changes {
        let m = &self.manifest;
        #[cfg(target_os = "macos")]
        if look < Look::All
            && let Some(changes) = self.changes_by_journal(m.files_below(within).len(), look)
        {
            return changes;
        }
        let top = m.find_dir(within).filter(|_| !within.is_empty());
        // What the index does not know, or where the rules above differ, needs the whole comparison.
        let Some(top) = top.filter(|i| self.same_rules_above(*i)) else { return self.changes_in((0..m.dirs).into_par_iter(), (0..m.files).into_par_iter(), None) };
        self.changes_in(m.dirs_below(within).into_par_iter(), m.files_below(within).into_par_iter(), Some(top))
    }

    /// Compares everything with the disk, but looks only at what the journal of macOS names: see `journal`. The first
    /// query looks at all, and from then on `seen` has the moment and what differed. `None`: this is not the way to do it.
    #[cfg(target_os = "macos")]
    fn changes_by_journal(&self, asked: usize, look: Look) -> Option<Changes> {
        let patience = match std::env::var("REDVIG_JOURNAL").as_deref() {
            Ok("0") => return None,
            Ok("always") => journal::PATIENCE,
            _ if asked < JOURNAL_FILES => return None,
            _ if asked < JOURNAL_SHORT_FILES => JOURNAL_SHORT,
            _ => journal::PATIENCE,
        };
        let m = &self.manifest;
        // Before anything is looked at: what happens meanwhile is asked for again next time.
        let now = journal::now(&self.root, &self.store)?;
        let path = self.store.join("seen");
        let old = Seen::read(&path).filter(|s| s.index == self.name && s.fits(&now));
        if let Some(mut seen) = old
            && let Some(events) = journal::since(&self.root, &self.store, &seen.moment, patience)
            && self.add_events(&events, &mut seen)
        {
            let files = seen.files.par_iter().map(|i| *i as usize);
            let mut changes = match look {
                Look::Shown => self.changes_in(seen.dirs.par_iter().map(|i| *i as usize), files, None),
                _ => self.changes_in((0..m.dirs).into_par_iter(), files, None),
            };
            changes.by_journal = true;
            // So that the next query has less to read.
            if now.event.wrapping_sub(seen.moment.event) > JOURNAL_STEP || events.len() > MAX_CHANGES {
                let _ = Seen { moment: now, ..self.seen(&changes, &seen) }.write(&path);
            }
            return Some(changes);
        }
        let changes = self.changes_in((0..m.dirs).into_par_iter(), (0..m.files).into_par_iter(), None);
        if !changes.too_many() {
            let time = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
            let new = Seen { index: self.name.clone(), moment: now, compared: time, dirs: Vec::new(), files: Vec::new() };
            let _ = self.seen(&changes, &new).write(&path);
        }
        Some(changes)
    }

    /// Whether a file is gone or another one than the index has, though the journal did not say so. Then the next query
    /// compares everything.
    pub fn stale(&self, file: usize) -> bool {
        let m = &self.manifest;
        let same = fs::symlink_metadata(join(&self.root, &m.path(file))).is_ok_and(|meta| {
            !meta.is_dir() && kind(&meta) == m.flags(file) & (manifest::LINK | manifest::SPECIAL) && stat(&meta) == m.stat(file)
        });
        if !same {
            let _ = fs::remove_file(self.store.join("seen"));
        }
        !same
    }

    /// What differs from the index: all that the next query must look at, besides new events.
    #[cfg(target_os = "macos")]
    fn seen(&self, changes: &Changes, like: &Seen) -> Seen {
        let mut dirs: Vec<u32> = changes.dirs_changed.iter().chain(&changes.dirs_gone).copied().collect();
        dirs.sort_unstable();
        dirs.dedup();
        let mut files: Vec<u32> = changes.files.keys().chain(&changes.linked).copied().collect();
        files.sort_unstable();
        files.dedup();
        Seen { index: self.name.clone(), dirs, files, ..*like }
    }

    /// Adds what the events name: the entry, the directory that has it, and all below it when that can differ.
    /// `false` when it is not clear what they name.
    #[cfg(target_os = "macos")]
    fn add_events(&self, events: &[journal::Event], seen: &mut Seen) -> bool {
        let m = &self.manifest;
        let (mut dirs, mut files): (HashSet<u32>, HashSet<u32>) = (seen.dirs.iter().copied().collect(), seen.files.iter().copied().collect());
        for (path, below) in events {
            // The signature covers what matters in `.git`.
            if path.starts_with(b".git/") {
                continue;
            }
            let (file, dir) = (m.find_file(path), m.find_dir(path));
            // The journal could spell such a name in another way than the index.
            if file.is_none() && dir.is_none() && !path.is_ascii() {
                return false;
            }
            files.extend(file.map(|i| i as u32));
            dirs.extend(dir.map(|i| i as u32));
            let parent = path.iter().rposition(|b| *b == b'/').map_or(&b""[..], |at| &path[..at]);
            dirs.extend(m.find_dir(parent).map(|i| i as u32));
            if *below {
                files.extend(m.files_below(path).map(|i| i as u32));
                dirs.extend(m.dirs_below(path).map(|i| i as u32));
            }
        }
        // In the order of the paths, as `changes_in` expects them.
        (seen.dirs, seen.files) = (dirs.into_iter().collect(), files.into_iter().collect());
        seen.dirs.sort_unstable();
        seen.files.sort_unstable();
        true
    }

    /// Whether the ignore files in the directories above this one are as recorded: they decide about files in it.
    fn same_rules_above(&self, mut dir: usize) -> bool {
        let m = &self.manifest;
        let known = m.rules();
        while m.dir_parent(dir) != dir {
            dir = m.dir_parent(dir);
            let path = m.dir_path(dir);
            for name in IGNORE_FILES {
                let rule = if path.is_empty() { name.to_vec() } else { [path, b"/", name].concat() };
                let now = fs::symlink_metadata(join(&self.root, &rule)).ok();
                let same = match (m.find_file(&rule), now) {
                    (Some(i), Some(meta)) => {
                        let flags = m.flags(i);
                        flags & manifest::RACY == 0
                            && kind(&meta) == flags & (manifest::LINK | manifest::SPECIAL)
                            && stat(&meta) == m.stat(i)
                    }
                    (Some(_), None) => false,
                    // The signature covers the state of those that the listing leaves out.
                    (None, Some(meta)) => meta.is_dir() || known.contains(&rule),
                    (None, None) => true,
                };
                if !same {
                    return false;
                }
            }
        }
        true
    }

    /// Compares these directories and files with the disk, and `top` if it is not one of the directories.
    fn changes_in(
        &self,
        dirs: impl IndexedParallelIterator<Item = usize>,
        files: impl IndexedParallelIterator<Item = usize>,
        top: Option<usize>,
    ) -> Changes {
        let m = &self.manifest;
        if signature(&self.root, &m.rules()) != m.signature {
            return Changes { rewalk: true, ..Default::default() };
        }
        #[cfg(target_os = "macos")]
        let linked = Mutex::new(Vec::new());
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
                let mut found: Vec<_> = dirs.with_min_len(64).filter_map(check).collect();
                // Above all others, so it comes first.
                top.and_then(check).into_iter().for_each(|t| found.insert(0, t));
                found
            },
            || {
                let check = |buf: &mut Vec<u8>, i: usize| {
                    m.write_path(i, buf);
                    let flags = m.flags(i);
                    match fs::symlink_metadata(self.root.join(bytes_path(buf))) {
                        Ok(meta) if !meta.is_dir() && kind(&meta) == flags & (manifest::LINK | manifest::SPECIAL) => {
                            #[cfg(target_os = "macos")]
                            if std::os::unix::fs::MetadataExt::nlink(&meta) > 1 {
                                linked.lock().unwrap_or_else(|e| e.into_inner()).push(i as u32);
                            }
                            let s = stat(&meta);
                            (s != m.stat(i) || flags & manifest::RACY != 0).then_some((i as u32, Some(s)))
                        }
                        _ => Some((i as u32, None)),
                    }
                };
                files.with_min_len(64).map_init(Vec::new, check).flatten().collect::<Vec<_>>()
            },
        );
        let mut out = Changes { files: files.into_iter().collect(), ..Default::default() };
        #[cfg(target_os = "macos")]
        {
            out.linked = linked.into_inner().unwrap_or_else(|e| e.into_inner());
        }
        out.rewalk = out.files.keys().any(|i| IGNORE_FILES.contains(&m.file_name(*i as usize)));
        dirs.iter().filter(|d| !d.1).for_each(|d| self.gone(d.0, &mut out));
        let changed: Vec<usize> = dirs.iter().filter(|d| d.1).map(|d| d.0).collect();
        out.dirs_changed = changed.iter().map(|i| *i as u32).collect();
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
