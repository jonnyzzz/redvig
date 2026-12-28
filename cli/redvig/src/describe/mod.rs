//! Search by description: "where are expired sessions removed?" gives the pieces of code that fit best.
//!
//! Each source file is cut into pieces of a few lines, and each piece has the weights of its heaviest words, with words
//! of a related meaning (`model`). They lie beside the text shards in files of their own (`table`), written by the
//! first query and shared between worktrees. A weight depends on the piece alone, so a change touches only its shard.
//!
//! The order of the answer: first by the weights, then by rules about code, after the ideas of semble (MIT,
//! https://github.com/MinishLab/semble): the names of files, declarations, several good pieces in a file, tests last.

pub mod model;
pub mod table;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;

use rayon::prelude::*;

use crate::index::new_id;
use crate::symbols::{Part, Stop, Symbols};
use model::{Encoder, MODEL, value};
use table::{Piece, Table, posting};

/// About the length of a piece, in bytes. One line is never cut.
const PIECE: usize = 750;
/// Larger files are data, or made by a program.
const MAX_FILE: usize = 1_000_000;
/// The pieces that the rules put in order.
const CANDIDATES: usize = 100;

pub struct Hit {
    pub part: usize,
    pub file: usize,
    pub start: usize,
    pub end: usize,
}

/// Cuts a text at line ends.
fn pieces(text: &[u8]) -> Vec<(usize, usize)> {
    let (mut out, mut start, mut at) = (Vec::new(), 0, 0);
    for line in text.split_inclusive(|b| *b == b'\n') {
        if at > start && at + line.len() - start > PIECE {
            out.push((start, at));
            start = at;
        }
        at += line.len();
    }
    out.push((start, at));
    out.retain(|(a, b)| !text[*a..*b].trim_ascii().is_empty());
    out
}

fn stem(path: &[u8]) -> &[u8] {
    let name = path.rsplit(|b| *b == b'/').next().unwrap_or(path);
    name.iter().rposition(|b| *b == b'.').filter(|i| *i > 0).map_or(name, |i| &name[..i])
}

/// The words of a text for BM25: the parts of each name, and a name of several parts as a whole.
fn terms(text: &[u8], mut found: impl FnMut(String)) {
    for name in String::from_utf8_lossy(text).split(|c: char| !c.is_alphanumeric() && c != '_').filter(|w| !w.is_empty()) {
        let all = parts(name);
        if all.len() > 1 {
            found(name.to_lowercase());
        }
        all.into_iter().filter(|w| w.len() > 1).for_each(&mut found);
    }
}

/// The weight of BM25 for each word, from 0 to 15, without how rare the word is. It depends on this piece alone, so that
/// worktrees can share it: the usual length of a piece is fixed.
fn weigh_terms(words: &mut [u32], mut found: impl FnMut(u32, u8)) {
    words.sort_unstable();
    let long = 1.2 * (0.25 + 0.75 * words.len() as f32 / PIECE_WORDS);
    for same in words.chunk_by(|a, b| a == b) {
        let n = same.len() as f32;
        found(same[0], (n / (n + long) * 15.0).round().clamp(1.0, 15.0) as u8);
    }
}

type Weighed = Vec<(usize, usize, Vec<(u32, u8)>)>;

const PIECE_WORDS: f32 = 100.0;

/// The most names of a piece that count once more.
const NAMES: usize = 8;

/// Weighs all files of a part. `None` when it was stopped.
fn build(part: &Part, stop: Stop) -> Option<Vec<u8>> {
    let files = part.table.files();
    let one = |encoder: &mut Encoder, file: usize| -> Weighed {
        let text = part.text(file);
        if stop() || part.table.file(file).language.is_none() || text.len() > MAX_FILE || text.contains(&0) {
            return Vec::new();
        }
        // The name of the file counts for each of its pieces, and the last directories a little.
        let path = part.path(file);
        let mut around = Vec::new();
        encoder.tokens(stem(&path), &mut around);
        around = around.repeat(3);
        path.rsplit(|b| *b == b'/').skip(1).take(3).for_each(|dir| encoder.tokens(dir, &mut around));
        let mut around_terms = Vec::new();
        (0..3).for_each(|_| terms(stem(&path), |w| around_terms.push(table::term(&w))));
        path.rsplit(|b| *b == b'/').skip(1).take(3).for_each(|dir| terms(dir, |w| around_terms.push(table::term(&w))));
        let mut names: Vec<(usize, &[u8])> = part.table.file(file).decls.map(|d| part.table.decl(d)).map(|d| (d.name_start, part.table.name(d.name as usize))).collect();
        names.sort_by_key(|n| n.0);
        let (mut tokens, mut words) = (Vec::new(), Vec::new());
        let mut weigh = |(start, end): (usize, usize)| {
            tokens.clear();
            encoder.tokens(&text[start..end], &mut tokens);
            tokens.extend_from_slice(&around);
            // The names that are declared here count once more, or that of the declaration that goes on here.
            let here = names.partition_point(|n| n.0 < start)..names.partition_point(|n| n.0 < end);
            let here = if here.is_empty() { here.start.saturating_sub(1)..here.start } else { here.start..here.end.min(here.start + NAMES) };
            let more: Vec<String> = names[here].iter().flat_map(|n| parts(&String::from_utf8_lossy(n.1))).collect();
            encoder.tokens(more.join(" ").as_bytes(), &mut tokens);
            let mut found = Vec::new();
            encoder.weigh(&tokens, |t, w| found.push((u32::from(t), w)));
            words.clear();
            words.extend_from_slice(&around_terms);
            terms(&text[start..end], |w| words.push(table::term(&w)));
            weigh_terms(&mut words, |t, w| found.push((t, w)));
            (start, end, found)
        };
        pieces(text).into_iter().map(&mut weigh).collect()
    };
    let weighed: Vec<Weighed> = (0..files).into_par_iter().with_max_len(16).map_init(Encoder::default, one).collect();
    if stop() {
        return None;
    }
    let (mut all, mut postings) = (Vec::new(), Vec::new());
    for (file, pieces) in weighed.into_iter().enumerate() {
        for (start, end, weights) in pieces {
            postings.extend(weights.into_iter().map(|(t, w)| posting(t, all.len(), w)));
            all.push(Piece { file: file as u32, start: start as u32, end: end as u32 });
        }
    }
    Some(table::encode(files, &all, postings))
}

fn stopped() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "cancelled")
}

/// The weights of a part, from their file or made now.
fn open(part: &Part, stop: Stop) -> io::Result<Table> {
    let Some((index, shard)) = part.shard() else {
        return Table::from_memory(build(part, stop).ok_or_else(stopped)?);
    };
    let path = index.words_path(shard);
    let whole = |t: &Table| t.files == part.table.files();
    if let Some(t) = Table::open(&path).ok().filter(whole) {
        return Ok(t);
    }
    let bytes = build(part, stop).ok_or_else(stopped)?;
    // As for the symbols: a file that cannot be written costs time, not the answer.
    let tmp = path.with_extension(format!("{:016x}.words", new_id()));
    if fs::write(&tmp, &bytes).and_then(|()| fs::rename(&tmp, &path)).is_err() {
        let _ = fs::remove_file(&tmp);
    } else if !index.has_shard(shard) {
        let _ = fs::remove_file(&path);
    }
    Table::open(&path).ok().filter(whole).map_or_else(|| Table::from_memory(bytes), Ok)
}

/// The best pieces for a description, the best one first. `keep` decides about files.
pub fn find(symbols: &Symbols, query: &str, most: usize, keep: impl Fn(usize, usize) -> bool + Sync, stop: Stop) -> io::Result<Vec<Hit>> {
    let tables = symbols.parts.par_iter().with_max_len(1).map(|p| open(p, stop)).collect::<io::Result<Vec<_>>>()?;
    // Two searches: by the model, which knows related words, and by the words themselves with BM25.
    let related = MODEL.query(query).into_iter().map(|(t, weight)| (u32::from(t), std::array::from_fn(|w| value(w as u8) * weight))).collect();
    let mut words = Vec::new();
    terms(query.as_bytes(), |w| if !STOP_WORDS.contains(&&w[..]) && !words.contains(&w) { words.push(w) });
    let pieces = tables.iter().map(|t| t.pieces).sum::<usize>() as f32;
    let same = words.iter().map(|w| {
        let term = table::term(w);
        let with = tables.iter().map(|t| t.count(term)).sum::<usize>() as f32;
        let rare = (1.0 + (pieces - with + 0.5) / (with + 0.5)).ln();
        (term, std::array::from_fn(|w| w as f32 / 15.0 * rare))
    }).collect();
    // The place in the order counts, not the score itself: those of two searches are not comparable.
    let mut scores: HashMap<(usize, usize), f32> = HashMap::new();
    // For the experiment only.
    let only = std::env::var("REDVIG_SEARCH_BY").unwrap_or_default();
    let orders = [("model", related), ("words", same)].into_iter().filter(|o: &(&str, Vec<_>)| only.is_empty() || only == o.0);
    for (_, wanted) in orders {
        for (n, at) in best(symbols, &tables, wanted, &keep).into_iter().enumerate() {
            *scores.entry(at).or_default() += 1.0 / (61.0 + n as f32);
        }
    }
    Ok(Ranking { symbols, tables: &tables, scores, paths: HashMap::new() }.order(query, most, keep))
}

/// The best pieces for some tokens, each with what its weights in a piece are worth.
fn best(symbols: &Symbols, tables: &[Table], wanted: Vec<(u32, [f32; 16])>, keep: &(impl Fn(usize, usize) -> bool + Sync)) -> Vec<(usize, usize)> {
    let best = |(p, table): (usize, &Table)| {
        let mut scores = vec![0f32; table.pieces];
        wanted.iter().for_each(|(token, values)| table.score(*token, *values, &mut scores));
        let mut found: Vec<(f32, usize, usize)> = Vec::new();
        let mut last = (usize::MAX, false);
        for (i, score) in scores.iter().enumerate().filter(|s| *s.1 > 0.0) {
            let file = table.piece(i).file as usize;
            if last.0 != file {
                last = (file, file < symbols.parts[p].table.files() && symbols.counts(p, file) && keep(p, file));
            }
            if last.1 {
                found.push((*score, p, i));
            }
        }
        cut(&mut found);
        found
    };
    let mut found: Vec<_> = tables.par_iter().enumerate().with_max_len(1).flat_map_iter(best).collect();
    cut(&mut found);
    // Pieces with the same score in the order of their paths, so that a changed file, which is in a part of its own,
    // does not change the answer.
    let mut named: Vec<_> = found.into_iter().map(|f| {
        let piece = tables[f.1].piece(f.2);
        (symbols.parts[f.1].path(piece.file as usize), piece.start, f)
    }).collect();
    named.sort_unstable_by(|a, b| b.2.0.total_cmp(&a.2.0).then_with(|| (&a.0, a.1).cmp(&(&b.0, b.1))));
    named.into_iter().take(CANDIDATES).map(|n| (n.2.1, n.2.2)).collect()
}

/// Keeps the best candidates, and all that are as good as the last of them.
fn cut(found: &mut Vec<(f32, usize, usize)>) {
    if found.len() > CANDIDATES {
        let least = found.select_nth_unstable_by(CANDIDATES - 1, |a, b| b.0.total_cmp(&a.0)).1.0;
        found.retain(|f| f.0 >= least);
    }
}

const STOP_WORDS: &[&str] = &[
    "an", "and", "are", "as", "at", "be", "by", "do", "does", "for", "from", "has", "have", "how", "if", "in", "is", "it", "not", "of", "on", "or",
    "the", "to", "was", "what", "when", "where", "which", "who", "why", "with",
];

/// The words of a name, in lower case: `getHTTPResponse` is get, http, response.
fn parts(name: &str) -> Vec<String> {
    let chars: Vec<char> = name.chars().collect();
    let mut out = vec![String::new()];
    for (i, c) in chars.iter().enumerate() {
        let before = i.checked_sub(1).map(|j| chars[j]);
        let starts = c.is_uppercase() && (before.is_some_and(|b| !b.is_uppercase()) || chars.get(i + 1).is_some_and(|n| n.is_lowercase()));
        if !c.is_alphanumeric() || starts {
            out.push(String::new());
        }
        if let (true, Some(last)) = (c.is_alphanumeric(), out.last_mut()) {
            last.extend(c.to_lowercase());
        }
    }
    out.retain(|w| !w.is_empty());
    out
}

/// The same word, or one begins with the other: "expired" and "expire".
fn alike(a: &str, b: &str) -> bool {
    a == b || (a.len().min(b.len()) >= 3 && (a.starts_with(b) || b.starts_with(a)))
}

fn plain(name: &str) -> String {
    name.to_lowercase().replace('_', "").trim_end_matches('s').into()
}

/// Whether a word is a name in code and not one of the language: `UserSession`, `user_session`, `Shop.open`.
fn is_name(word: &str) -> bool {
    let inner = |c: char| c.is_uppercase() || c == '_';
    word.chars().all(|c| c.is_alphanumeric() || "_.:#$".contains(c)) && word.chars().skip(1).any(inner) && word.chars().any(|c| c.is_lowercase() || c == '_')
}

struct Ranking<'a> {
    symbols: &'a Symbols,
    tables: &'a [Table],
    scores: HashMap<(usize, usize), f32>,
    paths: HashMap<(usize, usize), Vec<u8>>,
}

impl<'a> Ranking<'a> {
    fn file(&self, (part, piece): (usize, usize)) -> (usize, usize) {
        (part, self.tables[part].piece(piece).file as usize)
    }

    fn path(&mut self, file: (usize, usize)) -> &[u8] {
        self.paths.entry(file).or_insert_with(|| self.symbols.parts[file.0].path(file.1))
    }

    fn most(&self) -> f32 {
        self.scores.values().copied().fold(0.0, f32::max)
    }

    /// The names of the declarations that begin in a piece.
    fn declared(&self, at: (usize, usize)) -> Vec<&'a [u8]> {
        let (part, piece) = (&self.symbols.parts[at.0].table, self.tables[at.0].piece(at.1));
        let decls = part.file(piece.file as usize).decls.map(|d| part.decl(d));
        let inside = decls.filter(|d| (piece.start as usize..piece.end as usize).contains(&d.name_start));
        inside.map(|d| part.name(d.name as usize)).collect()
    }

    fn order(mut self, query: &str, most: usize, keep: impl Fn(usize, usize) -> bool) -> Vec<Hit> {
        self.several();
        let names: Vec<&str> = query.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric() && c != '_')).filter(|w| is_name(w)).collect();
        let alone = query.split_whitespace().count() == 1;
        if !alone {
            self.file_names(query);
        }
        let last: Vec<&str> = names.iter().map(|n| n.rsplit(['.', ':', '#']).next().unwrap_or(n)).collect();
        if !last.is_empty() {
            self.declarations(&last, if alone { 3.0 } else { 1.5 }, keep);
        } else if alone {
            self.declarations(&[query.trim()], 3.0, keep);
        }
        self.take(most)
    }

    /// The best piece of a file gets more when the file has several.
    fn several(&mut self) {
        let mut files: HashMap<(usize, usize), (f32, (usize, usize))> = HashMap::new();
        let mut all: Vec<_> = self.scores.iter().map(|(at, s)| (*at, *s)).collect();
        all.sort_unstable_by(|a, b| b.1.total_cmp(&a.1));
        for (at, score) in all {
            files.entry(self.file(at)).or_insert((0.0, at)).0 += score;
        }
        let (most, sum) = (self.most(), files.values().map(|f| f.0).fold(f32::MIN_POSITIVE, f32::max));
        for (score, at) in files.into_values() {
            *self.scores.entry(at).or_default() += 0.3 * most * score / sum;
        }
    }

    /// More for a file whose name, or that of its directory, has words of the query.
    fn file_names(&mut self, query: &str) {
        let words: HashSet<String> = query.split(|c: char| !c.is_alphanumeric() && c != '_').map(str::to_lowercase).collect();
        let words: Vec<String> = words.into_iter().filter(|w| w.len() > 2 && !STOP_WORDS.contains(&&w[..])).collect();
        let most = self.most();
        let mut known: HashMap<(usize, usize), f32> = HashMap::new();
        for at in self.scores.keys().copied().collect::<Vec<_>>() {
            let file = self.file(at);
            let share = *known.entry(file).or_insert_with(|| {
                let path = self.path(file).to_vec();
                let dir = path.rsplit(|b| *b == b'/').nth(1).unwrap_or_default();
                let named: Vec<String> = [stem(&path), dir].iter().flat_map(|n| {
                    let n = String::from_utf8_lossy(n).into_owned();
                    let mut all = parts(&n);
                    all.push(n.to_lowercase());
                    all
                }).collect();
                let hits = words.iter().filter(|w| named.iter().any(|n| alike(w, n))).count();
                hits as f32 / words.len().max(1) as f32
            });
            if share >= 0.1 {
                *self.scores.entry(at).or_default() += most * share;
            }
        }
    }

    /// More for a piece that declares one of these names, also when it was no candidate.
    fn declarations(&mut self, names: &[&str], factor: f32, keep: impl Fn(usize, usize) -> bool) {
        let unit = self.most() * factor;
        let fits = |path: &[u8]| {
            let stem = plain(&String::from_utf8_lossy(stem(path)));
            names.iter().any(|n| plain(n) == stem)
        };
        for at in self.scores.keys().copied().collect::<Vec<_>>() {
            if self.declared(at).iter().any(|d| names.iter().any(|n| n.as_bytes() == *d)) {
                let file = self.file(at);
                let more = if fits(self.path(file)) { 1.5 } else { 1.0 };
                *self.scores.entry(at).or_default() += unit * more;
            }
        }
        for (p, part) in self.symbols.parts.iter().enumerate() {
            for d in names.iter().filter_map(|n| part.table.find(n.as_bytes())).flat_map(|n| part.table.named(n)) {
                let (file, start) = (part.table.file_of(d), part.table.decl(d).name_start);
                if !self.symbols.counts(p, file) || !keep(p, file) || !fits(&part.path(file)) {
                    continue;
                }
                let has = |i: &usize| { let x = self.tables[p].piece(*i); (x.start as usize..x.end as usize).contains(&start) };
                if let Some(i) = self.tables[p].of_file(file).find(has) {
                    self.scores.entry((p, i)).or_insert(unit * 1.5);
                }
            }
        }
    }

    /// Less for tests, examples, and what only forwards; and less for each further piece of a file.
    fn take(mut self, most: usize) -> Vec<Hit> {
        let mut all = Vec::with_capacity(self.scores.len());
        for (at, score) in std::mem::take(&mut self.scores) {
            let file = self.file(at);
            let path = self.path(file).to_vec();
            let start = self.tables[at.0].piece(at.1).start;
            all.push((score * penalty(&path), path, start, at));
        }
        all.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then_with(|| (&a.1, a.2).cmp(&(&b.1, b.2))));
        let mut seen: HashMap<(usize, usize), i32> = HashMap::new();
        for (score, _, _, at) in &mut all {
            let n = seen.entry(self.file(*at)).or_default();
            *score *= 0.3f32.powi(*n);
            *n += 1;
        }
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        let hit = |(_, _, _, at): (f32, Vec<u8>, u32, (usize, usize))| {
            let piece = self.tables[at.0].piece(at.1);
            Hit { part: at.0, file: piece.file as usize, start: piece.start as usize, end: piece.end as usize }
        };
        all.into_iter().take(most).map(hit).collect()
    }
}

fn penalty(path: &[u8]) -> f32 {
    let dirs = ["compat", "_compat", "legacy", "example", "examples", "_examples", "docs_src", "doc_src"];
    let mut out = 1.0;
    if crate::tools::is_test(path) {
        out *= 0.3;
    }
    let mut parts: Vec<&[u8]> = path.split(|b| *b == b'/').collect();
    let name = parts.pop().unwrap_or_default();
    if parts.iter().any(|p| dirs.iter().any(|d| d.as_bytes() == *p)) {
        out *= 0.3;
    }
    match name {
        b"__init__.py" | b"package-info.java" => out * 0.5,
        _ if name.ends_with(b".d.ts") => out * 0.7,
        _ => out,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_end_with_lines_and_hold_all() {
        let line = format!("{}\n", "x".repeat(99));
        let text = [line.repeat(20), "y".repeat(2000), "\nlast".into()].concat();
        let all = pieces(text.as_bytes());
        assert_eq!(all[0], (0, 700));
        assert!(all.windows(2).all(|w| w[0].1 == w[1].0));
        assert_eq!(all.last().unwrap().1, text.len());
        assert!(pieces(b" \n\n").is_empty() && pieces(b"").is_empty());
    }

    #[test]
    fn names_and_words() {
        assert_eq!(parts("getHTTPResponse"), ["get", "http", "response"]);
        assert_eq!(parts("wake_up_process"), ["wake", "up", "process"]);
        assert!(is_name("UserSession") && is_name("user_session") && is_name("userSession"));
        assert!(!is_name("Where") && !is_name("session") && !is_name("TCP"));
        assert!(alike("expired", "expire") && !alike("ex", "expire"));
    }
}
