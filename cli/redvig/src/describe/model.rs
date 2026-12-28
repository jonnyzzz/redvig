//! The model of `redvig search`: minishlab/shimmer, a table of words. Each token has a weight, and related tokens with
//! theirs. No network runs: a text is the sum of the rows of its tokens. The words are English.
//!
//! `model/convert.py` makes the embedded file and describes its form. The formula is that of model2vec
//! (`SparseStaticModel`), with the parameters of the model.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::LazyLock;

static DATA: &[u8] = include_bytes!("../../model/shimmer.bin");

/// The most weights that are kept for a piece of text.
pub const KEPT: usize = 128;
/// Weights are stored in steps of `MOST / 15`.
const MOST: f32 = 1.2;
const K1: f32 = 0.2;
const POOL: f32 = 0.7;
const LENGTH: f32 = 0.4;
/// As in the tokenizer of the model.
const MAX_WORD: usize = 100;

/// Fast, for short words that nobody chooses to collide.
#[derive(Default)]
pub struct Fx(u64);

impl Hasher for Fx {
    fn write(&mut self, bytes: &[u8]) {
        for c in bytes.chunks(8) {
            let mut b = [0; 8];
            b[..c.len()].copy_from_slice(c);
            self.0 = (self.0.rotate_left(5) ^ u64::from_le_bytes(b)).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
    }
    fn finish(&self) -> u64 {
        self.0 ^ self.0 >> 32
    }
}

type Map<K, V> = HashMap<K, V, BuildHasherDefault<Fx>>;

pub struct Model {
    /// Tokens that start a word, and those that go on in one.
    first: Map<&'static [u8], u16>,
    next: Map<&'static [u8], u16>,
    /// The end of the row of each token.
    ends: Vec<u32>,
    codes: Vec<(u16, f32)>,
    /// The weight of each token for itself.
    pub own: Vec<f32>,
}

pub static MODEL: LazyLock<Model> = LazyLock::new(|| Model::read(DATA).expect("the embedded model is whole"));

impl Model {
    fn read(data: &'static [u8]) -> Option<Model> {
        let mut data = data.strip_prefix(b"rvmodel1")?;
        let mut take = |n: usize| data.split_off(..n);
        let count = u32::from_le_bytes(take(4)?.try_into().ok()?) as usize;
        let scale = f32::from_le_bytes(take(4)?.try_into().ok()?);
        let (mut first, mut next) = (Map::default(), Map::default());
        for id in 0..count {
            let len = take(1)?[0] as usize;
            let token = take(len)?;
            match token.strip_prefix(b"##") {
                Some(rest) if !rest.is_empty() => next.insert(rest, id as u16),
                // `[UNK]` and its like are no words.
                _ if len > 2 && token.starts_with(b"[") => None,
                _ => first.insert(token, id as u16),
            };
        }
        let (mut ends, mut codes, mut own) = (Vec::with_capacity(count), Vec::new(), vec![0.0; count]);
        for (id, own) in own.iter_mut().enumerate() {
            for _ in 0..take(1)?[0] {
                let c = take(4)?;
                let (to, weight) = (u16::from_le_bytes([c[0], c[1]]), u16::from_le_bytes([c[2], c[3]]));
                let weight = f32::from(weight) / 65535.0 * scale;
                if to as usize == id {
                    *own = weight;
                }
                codes.push((to, weight));
            }
            ends.push(codes.len() as u32);
        }
        Some(Model { first, next, ends, codes, own })
    }

    fn row(&self, token: u16) -> &[(u16, f32)] {
        let i = token as usize;
        &self.codes[if i == 0 { 0 } else { self.ends[i - 1] as usize }..self.ends[i] as usize]
    }

    /// The tokens of one word in lower case: the longest that fits, again and again. None when a part fits nothing.
    fn word(&self, word: &[u8], out: &mut Vec<u16>) {
        let (start, mut at) = (out.len(), 0);
        if word.len() > MAX_WORD {
            return;
        }
        while at < word.len() {
            let map = if at == 0 { &self.first } else { &self.next };
            let Some((len, id)) = (1..=word.len() - at).rev().find_map(|len| Some((len, *map.get(&word[at..at + len])?))) else {
                out.truncate(start);
                return;
            };
            out.push(id);
            at += len;
        }
    }

    /// The weights of a query: each of its tokens, once.
    pub fn query(&self, text: &str) -> Vec<(u16, f32)> {
        let mut tokens = Vec::new();
        Words::default().tokens(self, text.as_bytes(), &mut tokens);
        tokens.sort_unstable();
        let one = |t: &[u16]| (t[0], (t.len() as f32).sqrt() * self.own[t[0] as usize]);
        tokens.chunk_by(|a, b| a == b).map(one).filter(|t| t.1 > 0.0).collect()
    }
}

/// The tokens of words that were seen before: the same ones come all the time.
#[derive(Default)]
pub struct Words {
    known: Map<Box<[u8]>, Box<[u16]>>,
    lower: Vec<u8>,
}

impl Words {
    fn add(&mut self, model: &Model, out: &mut Vec<u16>) {
        if self.lower.is_empty() {
            return;
        }
        if let Some(ids) = self.known.get(&self.lower[..]) {
            out.extend_from_slice(ids);
        } else {
            let start = out.len();
            model.word(&self.lower, out);
            if self.known.len() < 1 << 16 {
                self.known.insert(self.lower.as_slice().into(), out[start..].into());
            }
        }
        self.lower.clear();
    }

    /// Splits at white space and around each punctuation mark, in lower case, as BERT does.
    pub fn tokens(&mut self, model: &Model, text: &[u8], out: &mut Vec<u16>) {
        for chunk in text.utf8_chunks() {
            for c in chunk.valid().chars() {
                match c {
                    'a'..='z' | '0'..='9' => self.lower.push(c as u8),
                    'A'..='Z' => self.lower.push(c as u8 | 0x20),
                    _ if c.is_ascii_graphic() => {
                        self.add(model, out);
                        self.lower.push(c as u8);
                        self.add(model, out);
                    }
                    _ if c.is_alphanumeric() => {
                        let mut buf = [0; 4];
                        c.to_lowercase().for_each(|c| self.lower.extend_from_slice(c.encode_utf8(&mut buf).as_bytes()));
                    }
                    _ => self.add(model, out),
                }
            }
            self.add(model, out);
        }
    }
}

/// Weighs pieces of text, one after the other.
pub struct Encoder {
    model: &'static Model,
    pub words: Words,
    sums: Vec<f32>,
    touched: Vec<u16>,
}

impl Default for Encoder {
    fn default() -> Self {
        Encoder { model: &MODEL, words: Words::default(), sums: vec![0.0; MODEL.own.len()], touched: Vec::new() }
    }
}

impl Encoder {
    pub fn tokens(&mut self, text: &[u8], out: &mut Vec<u16>) {
        self.words.tokens(self.model, text, out);
    }

    /// The heaviest tokens of a piece, each with a weight from 1 to 15.
    pub fn weigh(&mut self, tokens: &[u16], mut found: impl FnMut(u16, u8)) {
        let mut length = 0.0;
        for t in tokens {
            length += self.model.own[*t as usize];
            for (to, weight) in self.model.row(*t) {
                let sum = &mut self.sums[*to as usize];
                if *sum == 0.0 {
                    self.touched.push(*to);
                }
                *sum += weight;
            }
        }
        let norm = f32::max(length, 1.0).powf(-LENGTH);
        let mut all: Vec<(f32, u16, u8)> = Vec::with_capacity(self.touched.len());
        for t in self.touched.drain(..) {
            let sum = std::mem::take(&mut self.sums[t as usize]);
            let weight = MOST / (1.0 + K1 / (sum.powf(POOL) * norm));
            // What it adds to the score of a query that has this token.
            let worth = weight * self.model.own[t as usize];
            if worth > 0.0 {
                all.push((worth, t, (weight / MOST * 15.0).ceil().clamp(1.0, 15.0) as u8));
            }
        }
        if all.len() > KEPT {
            all.select_nth_unstable_by(KEPT, |a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
            all.truncate(KEPT);
        }
        all.into_iter().for_each(|(_, t, w)| found(t, w));
    }
}

/// The value of a stored weight.
pub fn value(weight: u8) -> f32 {
    f32::from(weight) / 15.0 * MOST
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(text: &str) -> Vec<u16> {
        let mut out = Vec::new();
        Words::default().tokens(&MODEL, text.as_bytes(), &mut out);
        out
    }

    #[test]
    fn words_split_as_in_the_tokenizer_of_the_model() {
        assert_eq!(MODEL.own.len(), 30000);
        assert_eq!(tokens("Session"), tokens("session"));
        assert_eq!(tokens("a.b"), [tokens("a"), tokens("."), tokens("b")].concat());
        assert_eq!(tokens(" \n\t").len(), 0);
        assert_eq!(tokens(&"x".repeat(101)).len(), 0);
        // Known in parts.
        assert!(tokens("getusersession").len() > 1);
    }

    #[test]
    fn a_piece_has_related_words_too() {
        let mut found = HashMap::new();
        Encoder::default().weigh(&tokens("delete the user"), |t, w| drop(found.insert(t, w)));
        assert!(found.contains_key(&tokens("delete")[0]));
        assert!(found.contains_key(&tokens("remove")[0]));
        assert!(found.values().all(|w| (1..=15).contains(w)));
    }
}
