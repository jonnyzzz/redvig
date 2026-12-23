//! A shard: an immutable, memory-mapped file with the contents of a run of
//! source files and the trigrams of each chunk of them.
//!
//! ```text
//! header   magic, content length, trigram count, postings length (4 × u64)
//! content  the files, back to back
//! table    per trigram, sorted: trigram u32, end of its postings u32
//! postings per trigram: chunk numbers, delta-coded varints
//! ```
//!
//! A chunk is a run of whole files, about [`CHUNK`] bytes: the unit of the
//! filter. Which file is in which chunk is in the manifest.

use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::Path;

use memmap2::Mmap;

use super::trigram::{Query, trigram};

/// The content size at which a chunk is closed.
pub const CHUNK: usize = 64 * 1024;
/// The content size a shard is planned for.
pub const SHARD: u64 = 16 * 1024 * 1024;

const MAGIC: u64 = u64::from_le_bytes(*b"rvshard1");
const HEADER: usize = 32;

/// Collects the contents of a shard, chunk by chunk.
#[derive(Default)]
pub struct Builder {
    pub content: Vec<u8>,
    /// Trigram and chunk number of every distinct pair.
    pairs: Vec<u64>,
}

/// The distinct trigrams of one chunk.
pub struct Trigrams {
    seen: Vec<u64>,
    found: Vec<u32>,
}

impl Trigrams {
    pub fn new() -> Self {
        Trigrams { seen: vec![0; 1 << 18], found: Vec::new() }
    }

    pub fn add(&mut self, text: &[u8]) {
        for w in text.windows(3) {
            if let Some(t) = trigram(w) {
                let (word, bit) = (t as usize / 64, 1u64 << (t % 64));
                if self.seen[word] & bit == 0 {
                    self.seen[word] |= bit;
                    self.found.push(t);
                }
            }
        }
    }

    /// The trigrams since the last call.
    pub fn take(&mut self) -> Vec<u32> {
        for t in &self.found {
            self.seen[*t as usize / 64] = 0;
        }
        std::mem::take(&mut self.found)
    }
}

impl Builder {
    pub fn chunk(&mut self, number: u32, trigrams: &[u32]) {
        self.pairs.extend(trigrams.iter().map(|t| u64::from(*t) << 32 | u64::from(number)));
    }

    pub fn write(mut self, path: &Path) -> io::Result<()> {
        self.pairs.sort_unstable();
        let (mut table, mut postings) = (Vec::new(), Vec::new());
        for run in self.pairs.chunk_by(|a, b| a >> 32 == b >> 32) {
            let mut last = 0;
            for pair in run {
                let chunk = *pair as u32;
                varint(&mut postings, chunk - last);
                last = chunk;
            }
            table.extend_from_slice(&((run[0] >> 32) as u32).to_le_bytes());
            table.extend_from_slice(&(postings.len() as u32).to_le_bytes());
        }
        let mut out = BufWriter::with_capacity(1 << 20, File::create(path)?);
        for n in [MAGIC, self.content.len() as u64, table.len() as u64 / 8, postings.len() as u64] {
            out.write_all(&n.to_le_bytes())?;
        }
        out.write_all(&self.content)?;
        out.write_all(&table)?;
        out.write_all(&postings)?;
        out.flush()
    }
}

fn varint(out: &mut Vec<u8>, mut n: u32) {
    while n >= 0x80 {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

pub struct Shard {
    map: Mmap,
    content: usize,
    trigrams: usize,
}

impl Shard {
    pub fn open(path: &Path) -> io::Result<Shard> {
        let map = super::map(path)?;
        let bad = || io::Error::new(io::ErrorKind::InvalidData, format!("damaged index file {}", path.display()));
        let word = |i: usize| map.get(i * 8..i * 8 + 8).map(|b| u64::from_le_bytes(b.try_into().unwrap_or_default()));
        let (Some(MAGIC), Some(content), Some(trigrams), Some(postings)) = (word(0), word(1), word(2), word(3)) else {
            return Err(bad());
        };
        let size = [content, trigrams.saturating_mul(8), postings].iter().fold(HEADER as u64, |a, b| a.saturating_add(*b));
        if size != map.len() as u64 {
            return Err(bad());
        }
        Ok(Shard { map, content: content as usize, trigrams: trigrams as usize })
    }

    /// File contents. Out-of-range requests of a damaged manifest give nothing.
    pub fn content(&self, offset: u64, len: u64) -> &[u8] {
        let start = HEADER.saturating_add(offset as usize);
        let end = start.saturating_add(len as usize);
        if end > HEADER + self.content { &[] } else { &self.map[start..end] }
    }

    fn table(&self, i: usize) -> (u32, u32) {
        let at = HEADER + self.content + i * 8;
        let n = |at: usize| u32::from_le_bytes([self.map[at], self.map[at + 1], self.map[at + 2], self.map[at + 3]]);
        (n(at), n(at + 4))
    }

    /// Marks the chunks that have a trigram.
    fn mark(&self, t: u32, out: &mut Bits) {
        let (mut lo, mut hi) = (0, self.trigrams);
        while lo < hi {
            let mid = (lo + hi) / 2;
            if self.table(mid).0 < t { lo = mid + 1 } else { hi = mid }
        }
        if lo == self.trigrams || self.table(lo).0 != t {
            return;
        }
        let start = if lo == 0 { 0 } else { self.table(lo - 1).1 };
        let base = HEADER + self.content + self.trigrams * 8;
        let list = self.map.get(base + start as usize..base + self.table(lo).1 as usize).unwrap_or(&[]);
        let (mut chunk, mut n, mut shift) = (0u32, 0u32, 0);
        for b in list {
            n |= u32::from(b & 0x7f) << shift;
            if b & 0x80 != 0 {
                shift = (shift + 7) % 32;
                continue;
            }
            chunk = chunk.wrapping_add(n);
            out.set(chunk as usize);
            (n, shift) = (0, 0);
        }
    }

    /// The candidate chunks of a query, of `chunks` in this shard.
    pub fn candidates(&self, query: &Query, chunks: usize) -> Bits {
        match query {
            Query::All => Bits::new(chunks, true),
            Query::Tri(t) => {
                let mut bits = Bits::new(chunks, false);
                self.mark(*t, &mut bits);
                bits
            }
            Query::And(list) => {
                let mut bits = Bits::new(chunks, true);
                for q in list {
                    bits.combine(&self.candidates(q, chunks), |a, b| a & b);
                    if bits.none() {
                        break;
                    }
                }
                bits
            }
            Query::Or(list) => {
                let mut bits = Bits::new(chunks, false);
                for q in list {
                    bits.combine(&self.candidates(q, chunks), |a, b| a | b);
                }
                bits
            }
        }
    }
}

pub struct Bits(Vec<u64>);

impl Bits {
    pub fn new(len: usize, value: bool) -> Bits {
        Bits(vec![if value { u64::MAX } else { 0 }; len.div_ceil(64)])
    }
    pub fn set(&mut self, i: usize) {
        if let Some(w) = self.0.get_mut(i / 64) {
            *w |= 1 << (i % 64);
        }
    }
    pub fn get(&self, i: usize) -> bool {
        self.0.get(i / 64).is_some_and(|w| w & (1 << (i % 64)) != 0)
    }
    fn combine(&mut self, other: &Bits, f: impl Fn(u64, u64) -> u64) {
        self.0.iter_mut().zip(&other.0).for_each(|(a, b)| *a = f(*a, *b));
    }
    fn none(&self) -> bool {
        self.0.iter().all(|w| *w == 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let path = std::env::temp_dir().join(format!("redvig-shard-{}", std::process::id()));
        let mut b = Builder::default();
        let mut t = Trigrams::new();
        // 300 chunks: posting lists with one- and two-byte deltas.
        for n in 0..300u32 {
            let text = format!("Chunk number{n}end{}", if n % 150 == 7 { " rare" } else { "" });
            b.content.extend_from_slice(text.as_bytes());
            t.add(text.as_bytes());
            let found = t.take();
            b.chunk(n, &found);
        }
        b.write(&path).unwrap();
        let s = Shard::open(&path).unwrap();
        assert_eq!(s.content(0, 5), b"Chunk");
        assert_eq!(s.content(u64::MAX, 5), b"");
        let tri = |x: &str| Query::Tri(trigram(x.as_bytes()).unwrap());
        let hits = |q: &Query| (0..300).filter(|i| s.candidates(q, 300).get(*i)).collect::<Vec<_>>();
        assert_eq!(hits(&tri("rar")), [7, 157]);
        assert_eq!(hits(&tri("CHU")).len(), 300);
        assert_eq!(hits(&tri("zzz")), [0usize; 0]);
        assert_eq!(hits(&tri("rar").and(tri("7en"))), [7, 157]);
        assert_eq!(hits(&tri("rar").or(tri("299"))), [7, 157, 299]);
        // Windows does not write to a mapped file.
        drop(s);
        std::fs::write(&path, b"rvshard1 but short").unwrap();
        assert!(Shard::open(&path).is_err());
        std::fs::remove_file(&path).unwrap();
    }
}
