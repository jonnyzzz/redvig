//! The manifest: every directory and file of a repository, where the contents
//! are, and the file system state they were read in. Memory-mapped, so a
//! one-shot command does not parse 300 000 records.

use std::cmp::Ordering;
use std::io;
use std::path::Path;

use memmap2::Mmap;

const MAGIC: u64 = u64::from_le_bytes(*b"rvmanif3");
const HEADER: usize = 64;
const DIR: usize = 32;
const FILE: usize = 64;
const SHARD: usize = 16;

/// The file system state of an entry: any change to the contents changes it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Stat {
    pub size: u64,
    pub mtime: i64,
    pub ctime: i64,
    pub ino: u64,
}

/// A symbolic link: listed, never followed.
pub const LINK: u32 = 1;
/// Stored up to and including its first NUL byte.
pub const BINARY: u32 = 2;
/// Not stored: too large, or unreadable at the time. Read when searched.
pub const LIVE: u32 = 4;
/// Written just before it was read: the time stamps cannot tell whether it
/// changed since, so it counts as changed.
pub const RACY: u32 = 8;

/// A hidden name that an ignore file explicitly wants (`!.gitignore`): found
/// without `--hidden`.
pub const SHOWN: u32 = 16;

/// A socket, a pipe, or a device. Always with `LINK`: listed, never read.
pub const SPECIAL: u32 = 32;

#[derive(Clone, Debug, Default)]
pub struct DirRecord {
    pub path: Vec<u8>,
    pub parent: u32,
    /// `RACY` and `SHOWN`.
    pub flags: u32,
    pub stat: Stat,
}

#[derive(Clone, Debug, Default)]
pub struct FileRecord {
    pub dir: u32,
    pub name: Vec<u8>,
    pub flags: u32,
    pub stat: Stat,
    pub offset: u64,
    pub stored: u64,
}

/// One shard: its file name, and the end of its run of chunks.
#[derive(Clone, Copy, Debug)]
pub struct ShardRecord {
    pub id: u64,
    pub end_chunk: u32,
}

/// The order of all paths: a directory's contents stay together.
pub fn order(a: &[u8], b: &[u8]) -> Ordering {
    let key = |b: &u8| if *b == b'/' { 0 } else { u16::from(*b) + 1 };
    a.iter().map(key).cmp(b.iter().map(key))
}

pub struct Data<'a> {
    pub signature: u64,
    pub dirs: &'a [DirRecord],
    pub files: &'a [FileRecord],
    /// Per chunk, the end of its run of files.
    pub chunks: &'a [u32],
    pub shards: &'a [ShardRecord],
    /// The ignore files that are themselves ignored, and so not among `files`.
    pub rules: &'a [Vec<u8>],
}

pub fn encode(data: &Data) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER + data.files.len() * (FILE + 24));
    let mut strings = Vec::new();
    let mut intern = |s: &[u8]| {
        strings.extend_from_slice(s);
        ((strings.len() - s.len()) as u32, s.len() as u32)
    };
    let u32s = |out: &mut Vec<u8>, v: &[u32]| v.iter().for_each(|n| out.extend_from_slice(&n.to_le_bytes()));
    let u64s = |out: &mut Vec<u8>, v: &[u64]| v.iter().for_each(|n| out.extend_from_slice(&n.to_le_bytes()));
    let counts = [data.dirs.len(), data.files.len(), data.chunks.len(), data.shards.len()].map(|n| n as u64);
    u64s(&mut out, &[MAGIC, data.signature, counts[0], counts[1], counts[2], counts[3], 0, 0]);
    for d in data.dirs {
        let (at, len) = intern(&d.path);
        u32s(&mut out, &[at, len, d.parent, d.flags]);
        u64s(&mut out, &[d.stat.mtime as u64, d.stat.ctime as u64]);
    }
    for f in data.files {
        let (at, len) = intern(&f.name);
        u32s(&mut out, &[f.dir, at, len, f.flags]);
        let s = f.stat;
        u64s(&mut out, &[s.size, s.mtime as u64, s.ctime as u64, s.ino, f.offset, f.stored]);
    }
    for s in data.shards {
        u64s(&mut out, &[s.id, u64::from(s.end_chunk)]);
    }
    u32s(&mut out, data.chunks);
    out.extend_from_slice(&strings);
    let rules = out.len() as u64;
    // No path has a NUL.
    out.extend_from_slice(&data.rules.join(&0));
    let total = out.len() as u64;
    out[48..56].copy_from_slice(&total.to_le_bytes());
    out[56..64].copy_from_slice(&rules.to_le_bytes());
    out
}

pub struct Manifest {
    map: Mmap,
    pub signature: u64,
    pub dirs: usize,
    pub files: usize,
    pub chunks: usize,
    pub shards: usize,
    strings: usize,
    rules: usize,
}

impl Manifest {
    pub fn open(path: &Path) -> io::Result<Manifest> {
        let map = super::map(path)?;
        let bad = || io::Error::new(io::ErrorKind::InvalidData, format!("damaged index file {}", path.display()));
        if map.len() < HEADER {
            return Err(bad());
        }
        let word = |i: usize| u64::from_le_bytes(map[i * 8..i * 8 + 8].try_into().unwrap_or_default());
        let [dirs, files, chunks, shards] = [2, 3, 4, 5].map(|i| word(i) as usize);
        if word(0) != MAGIC || word(6) != map.len() as u64 || [dirs, files, chunks, shards].iter().any(|n| *n > map.len()) {
            return Err(bad());
        }
        let strings = HEADER + dirs * DIR + files * FILE + shards * SHARD + chunks * 4;
        let rules = word(7) as usize;
        if strings > rules || rules > map.len() {
            return Err(bad());
        }
        let signature = word(1);
        Ok(Manifest { map, signature, dirs, files, chunks, shards, strings, rules })
    }

    /// The ignore files that are themselves ignored.
    pub fn rules(&self) -> Vec<Vec<u8>> {
        self.map[self.rules..].split(|b| *b == 0).filter(|r| !r.is_empty()).map(<[u8]>::to_vec).collect()
    }

    fn u32(&self, at: usize) -> u32 {
        u32::from_le_bytes([self.map[at], self.map[at + 1], self.map[at + 2], self.map[at + 3]])
    }
    fn u64(&self, at: usize) -> u64 {
        u64::from(self.u32(at)) | u64::from(self.u32(at + 4)) << 32
    }
    fn string(&self, at: u32, len: u32) -> &[u8] {
        let start = self.strings + at as usize;
        self.map.get(start..start + len as usize).unwrap_or(&[])
    }
    fn dir_at(&self, i: usize) -> usize {
        HEADER + i * DIR
    }
    fn file_at(&self, i: usize) -> usize {
        HEADER + self.dirs * DIR + i * FILE
    }

    /// The path of a directory, relative to the root; the root itself is empty.
    pub fn dir_path(&self, i: usize) -> &[u8] {
        let at = self.dir_at(i);
        self.string(self.u32(at), self.u32(at + 4))
    }
    pub fn dir_parent(&self, i: usize) -> usize {
        self.u32(self.dir_at(i) + 8) as usize
    }
    /// The recorded state, or `None` when it cannot prove anything.
    pub fn dir_stat(&self, i: usize) -> Option<(i64, i64)> {
        let at = self.dir_at(i);
        (self.u32(at + 12) & RACY == 0).then(|| (self.u64(at + 16) as i64, self.u64(at + 24) as i64))
    }

    pub fn dir_shown(&self, i: usize) -> bool {
        self.u32(self.dir_at(i) + 12) & SHOWN != 0
    }

    pub fn file_dir(&self, i: usize) -> usize {
        self.u32(self.file_at(i)) as usize
    }
    pub fn file_name(&self, i: usize) -> &[u8] {
        let at = self.file_at(i);
        self.string(self.u32(at + 4), self.u32(at + 8))
    }
    pub fn flags(&self, i: usize) -> u32 {
        self.u32(self.file_at(i) + 12)
    }
    pub fn stat(&self, i: usize) -> Stat {
        let at = self.file_at(i) + 16;
        Stat { size: self.u64(at), mtime: self.u64(at + 8) as i64, ctime: self.u64(at + 16) as i64, ino: self.u64(at + 24) }
    }
    /// Offset in the shard, and length.
    pub fn stored(&self, i: usize) -> (u64, u64) {
        let at = self.file_at(i) + 48;
        (self.u64(at), self.u64(at + 8))
    }
    pub fn write_path(&self, i: usize, out: &mut Vec<u8>) {
        out.clear();
        out.extend_from_slice(self.dir_path(self.file_dir(i)));
        if !out.is_empty() {
            out.push(b'/');
        }
        out.extend_from_slice(self.file_name(i));
    }
    pub fn path(&self, i: usize) -> Vec<u8> {
        let mut out = Vec::new();
        self.write_path(i, &mut out);
        out
    }

    pub fn shard(&self, i: usize) -> ShardRecord {
        let at = self.file_at(self.files) + i * SHARD;
        ShardRecord { id: self.u64(at), end_chunk: self.u64(at + 8) as u32 }
    }
    pub fn chunk_end(&self, i: usize) -> usize {
        self.u32(self.file_at(self.files) + self.shards * SHARD + i * 4) as usize
    }

    /// The shard of a file.
    pub fn shard_of(&self, file: usize) -> usize {
        let find = |len: usize, end: &dyn Fn(usize) -> usize, x: usize| {
            let (mut lo, mut hi) = (0, len);
            while lo < hi {
                let mid = (lo + hi) / 2;
                if end(mid) <= x { lo = mid + 1 } else { hi = mid }
            }
            lo
        };
        let chunk = find(self.chunks, &|c| self.chunk_end(c), file);
        find(self.shards, &|s| self.shard(s).end_chunk as usize, chunk)
    }

    /// The files of a shard.
    pub fn shard_files(&self, s: usize) -> std::ops::Range<usize> {
        let first_file = |chunk: usize| if chunk == 0 { 0 } else { self.chunk_end(chunk - 1) };
        let first = if s == 0 { 0 } else { self.shard(s - 1).end_chunk as usize };
        first_file(first)..first_file(self.shard(s).end_chunk as usize)
    }

    /// The first file at or after a path.
    pub fn lower_bound(&self, path: &[u8]) -> usize {
        let mut buf = Vec::new();
        partition(self.files, |i| {
            self.write_path(i, &mut buf);
            order(&buf, path) == Ordering::Less
        })
    }
    /// The files below a directory.
    pub fn files_below(&self, dir: &[u8]) -> std::ops::Range<usize> {
        self.below(dir, self.files, |i, buf| self.write_path(i, buf))
    }
    /// The directories below a directory, without itself.
    pub fn dirs_below(&self, dir: &[u8]) -> std::ops::Range<usize> {
        let write = |i: usize, buf: &mut Vec<u8>| {
            buf.clear();
            buf.extend_from_slice(self.dir_path(i));
        };
        if dir.is_empty() { 1.min(self.dirs)..self.dirs } else { self.below(dir, self.dirs, write) }
    }
    fn below(&self, dir: &[u8], len: usize, write: impl Fn(usize, &mut Vec<u8>)) -> std::ops::Range<usize> {
        if dir.is_empty() {
            return 0..len;
        }
        let prefix = [dir, b"/"].concat();
        let mut buf = Vec::new();
        let start = partition(len, |i| {
            write(i, &mut buf);
            order(&buf, &prefix) == Ordering::Less
        });
        let end = partition(len, |i| {
            write(i, &mut buf);
            i < start || buf.starts_with(&prefix)
        });
        start..end
    }
    pub fn find_file(&self, path: &[u8]) -> Option<usize> {
        let i = self.lower_bound(path);
        (i < self.files && self.path(i) == path).then_some(i)
    }
    pub fn dir_lower_bound(&self, path: &[u8]) -> usize {
        partition(self.dirs, |i| order(self.dir_path(i), path) == Ordering::Less)
    }
    pub fn find_dir(&self, path: &[u8]) -> Option<usize> {
        let i = self.dir_lower_bound(path);
        (i < self.dirs && self.dir_path(i) == path).then_some(i)
    }
}

/// The first `i < len` for which `before` is false.
fn partition(len: usize, mut before: impl FnMut(usize) -> bool) -> usize {
    let (mut lo, mut hi) = (0, len);
    while lo < hi {
        let mid = (lo + hi) / 2;
        if before(mid) { lo = mid + 1 } else { hi = mid }
    }
    lo
}
