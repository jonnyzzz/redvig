//! The weights of the pieces of a run of files: one file beside each text shard, memory-mapped and never changed.
//!
//! ```text
//! header    magic (8 bytes), files, pieces, tokens, length of the postings (4 × u32)
//! pieces    file, start, end (3 × u32), in the order of the files
//! tokens    token, end of its postings (2 × u32), sorted
//! postings  per token: piece numbers as differences, with the weight in the low 4 bits, as varints
//! ```

use std::io;
use std::path::Path;

use memmap2::Mmap;

use super::model::value;

/// Changes with the pieces, the model, and this form.
const MAGIC: &[u8; 8] = b"rvwords1";
const HEADER: usize = 24;

enum Bytes {
    Map(Mmap),
    Memory(Vec<u8>),
}

pub struct Table {
    bytes: Bytes,
    pub files: usize,
    pub pieces: usize,
    tokens: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub file: u32,
    pub start: u32,
    pub end: u32,
}

/// `postings`: token, piece, weight.
pub fn encode(files: usize, pieces: &[Piece], mut postings: Vec<u64>) -> Vec<u8> {
    postings.sort_unstable();
    let (mut tokens, mut lists) = (Vec::new(), Vec::new());
    for run in postings.chunk_by(|a, b| a >> 40 == b >> 40) {
        let mut last = 0;
        for p in run {
            let (piece, weight) = ((p >> 8) as u32, *p as u8 & 15);
            let mut n = (piece - last) << 4 | u32::from(weight);
            last = piece;
            while n >= 0x80 {
                lists.push(n as u8 | 0x80);
                n >>= 7;
            }
            lists.push(n as u8);
        }
        tokens.extend_from_slice(&[(run[0] >> 40) as u32, lists.len() as u32]);
    }
    let mut out = Vec::with_capacity(HEADER + pieces.len() * 12 + tokens.len() * 4 + lists.len());
    out.extend_from_slice(MAGIC);
    let head = [files, pieces.len(), tokens.len() / 2, lists.len()].map(|n| n as u32);
    let numbers = head.into_iter().chain(pieces.iter().flat_map(|p| [p.file, p.start, p.end])).chain(tokens);
    numbers.for_each(|n| out.extend_from_slice(&n.to_le_bytes()));
    out.extend_from_slice(&lists);
    out
}

pub fn posting(token: u16, piece: usize, weight: u8) -> u64 {
    u64::from(token) << 40 | (piece as u64) << 8 | u64::from(weight)
}

impl Table {
    pub fn open(path: &Path) -> io::Result<Table> {
        Table::new(Bytes::Map(crate::index::map(path)?))
    }

    pub fn from_memory(bytes: Vec<u8>) -> io::Result<Table> {
        Table::new(Bytes::Memory(bytes))
    }

    fn new(bytes: Bytes) -> io::Result<Table> {
        let mut t = Table { bytes, files: 0, pieces: 0, tokens: 0 };
        let b = t.bytes();
        let bad = || io::Error::new(io::ErrorKind::InvalidData, "a damaged file of weights");
        if b.len() < HEADER || &b[..8] != MAGIC {
            return Err(bad());
        }
        let [files, pieces, tokens, lists] = [8, 12, 16, 20].map(|at| t.number(at) as usize);
        if HEADER + pieces * 12 + tokens * 8 + lists != b.len() {
            return Err(bad());
        }
        (t.files, t.pieces, t.tokens) = (files, pieces, tokens);
        Ok(t)
    }

    fn bytes(&self) -> &[u8] {
        match &self.bytes {
            Bytes::Map(m) => m,
            Bytes::Memory(v) => v,
        }
    }

    fn number(&self, at: usize) -> u32 {
        self.bytes().get(at..at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn piece(&self, i: usize) -> Piece {
        let at = HEADER + i * 12;
        Piece { file: self.number(at), start: self.number(at + 4), end: self.number(at + 8) }
    }

    /// The pieces of a file.
    pub fn of_file(&self, file: usize) -> std::ops::Range<usize> {
        let bound = |file: usize| {
            let (mut lo, mut hi) = (0, self.pieces);
            while lo < hi {
                let mid = (lo + hi) / 2;
                if (self.piece(mid).file as usize) < file { lo = mid + 1 } else { hi = mid }
            }
            lo
        };
        bound(file)..bound(file + 1)
    }

    /// Adds what a token of the query gives to each piece.
    pub fn score(&self, token: u16, weight: f32, scores: &mut [f32]) {
        let base = HEADER + self.pieces * 12;
        let (mut lo, mut hi) = (0, self.tokens);
        while lo < hi {
            let mid = (lo + hi) / 2;
            if self.number(base + mid * 8) < u32::from(token) { lo = mid + 1 } else { hi = mid }
        }
        if lo == self.tokens || self.number(base + lo * 8) != u32::from(token) {
            return;
        }
        let start = if lo == 0 { 0 } else { self.number(base + lo * 8 - 4) as usize };
        let lists = base + self.tokens * 8;
        let list = self.bytes().get(lists + start..lists + self.number(base + lo * 8 + 4) as usize).unwrap_or(&[]);
        let values: [f32; 16] = std::array::from_fn(|w| value(w as u8) * weight);
        let (mut piece, mut n, mut shift) = (0u32, 0u32, 0);
        for b in list {
            n |= u32::from(b & 0x7f) << shift;
            if b & 0x80 != 0 {
                shift = (shift + 7) % 32;
                continue;
            }
            piece = piece.wrapping_add(n >> 4);
            if let Some(s) = scores.get_mut(piece as usize) {
                *s += values[n as usize & 15];
            }
            (n, shift) = (0, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let pieces: Vec<Piece> = (0..400).map(|i| Piece { file: i / 3, start: i % 3 * 10, end: i % 3 * 10 + 10 }).collect();
        let postings = vec![posting(7, 399, 15), posting(7, 2, 1), posting(29999, 0, 5), posting(7, 3, 15)];
        let bytes = encode(134, &pieces, postings);
        let t = Table::from_memory(bytes.clone()).unwrap();
        assert_eq!((t.files, t.pieces, t.piece(4)), (134, 400, pieces[4]));
        assert_eq!((t.of_file(0), t.of_file(133), t.of_file(200)), (0..3, 399..400, 400..400));
        let mut scores = vec![0.0; 400];
        t.score(7, 2.0, &mut scores);
        t.score(8, 2.0, &mut scores);
        assert_eq!(scores.iter().filter(|s| **s > 0.0).count(), 3);
        assert!((scores[399] - 2.4).abs() < 1e-6 && (scores[2] - 0.16).abs() < 1e-6);
        assert!(Table::from_memory(bytes[..bytes.len() - 1].to_vec()).is_err());
        assert!(Table::from_memory(b"rvwords0".to_vec()).is_err());
    }
}
