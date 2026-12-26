//! The symbols of a run of files, in one memory-mapped, immutable file. Records
//! have a fixed size and name each other by number, so a query walks them where
//! they are, and nothing is read into a graph first.
//!
//! ```text
//! header   magic, fingerprint, and the number of files, names, declarations,
//!          references, imports, and bytes of text (8 × u64)
//! files    package, end of its declarations, end of its imports, flags
//! names    text offset, length, end of its places in `named`, end of its references
//! decls    name, parent or the name of an owner, name start, signature start, its end, kind and flags, end
//! named    declaration numbers, by name
//! refs     kind and offset, and the declaration or file around it, by name
//! imports  name, flags
//! text     the names, sorted, a line each, so that a regex can run over all of them at once
//! ```
//!
//! All numbers are little-endian u32. Records are in the order of the files and
//! of the text; an `end` is the place after the last record, and the previous
//! record has the first. Offsets are bytes in the source file.

use std::borrow::Cow;
use std::collections::HashMap;
use std::io;
use std::ops::Range;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use grep_matcher::Matcher;
use grep_regex::{RegexMatcher, RegexMatcherBuilder};
use memmap2::Mmap;

use super::extract::Parsed;
use super::languages::{FINGERPRINT, LANGUAGES};

const MAGIC: u64 = u64::from_le_bytes(*b"rvsymbl4");
const HEADER: usize = 64;
/// Words per record of each section.
const SIZES: [usize; 6] = [4, 4, 7, 1, 2, 2];
const FILES: usize = 0;
const NAMES: usize = 1;
const DECLS: usize = 2;
const NAMED: usize = 3;
const REFS: usize = 4;
const IMPORTS: usize = 5;

/// No package, no parent.
pub const NONE: u32 = u32::MAX;

/// Flags of a file. The low byte is its language and one, or 0 for a file that
/// is no source file.
pub const PARTIAL: u32 = 1 << 8;
/// Too large or too complicated: nothing of it is here.
pub const LEFT_OUT: u32 = 1 << 9;

/// Flags of a declaration: it has a body, and other files cannot name it.
pub const BODY: u32 = 1 << 8;
pub const PRIVATE: u32 = 1 << 9;

/// Flags of an import.
pub const WILDCARD: u32 = 1;
pub const STATIC: u32 = 2;

/// In a declaration, the parent is the name of a type.
const OWNER: u32 = 1 << 31;
/// In a reference, the second word names a file and not a declaration.
const IN_FILE: u32 = 1 << 31;
const OFFSET_BITS: u32 = 28;

macro_rules! kinds {
    ($(#[$doc:meta])* $type:ident { $($name:ident = $text:literal),* }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        #[repr(u8)]
        pub enum $type { $($name),* }

        impl $type {
            pub const ALL: &'static [$type] = &[$($type::$name),*];
            pub fn text(self) -> &'static str {
                match self { $($type::$name => $text),* }
            }
            pub fn named(text: &str) -> Option<$type> {
                Self::ALL.iter().copied().find(|k| k.text() == text)
            }
            fn number(n: u32) -> Option<$type> {
                Self::ALL.get(n as usize).copied()
            }
        }
    };
}

kinds! {
    /// What a declaration declares.
    Kind {
        Class = "class", Interface = "interface", Enum = "enum", Record = "record", Annotation = "annotation",
        Struct = "struct", Union = "union", Trait = "trait", Type = "type",
        Method = "method", Constructor = "constructor", Function = "function", Macro = "macro",
        Field = "field", Constant = "constant", Variable = "variable", Module = "module"
    }
}

kinds! {
    /// How a name is used.
    RefKind { Call = "call", Type = "type", Inherit = "inherit", Import = "import", Other = "other", Path = "path" }
}

impl Kind {
    pub fn is_type(self) -> bool {
        self as u8 <= Kind::Type as u8
    }
    pub fn is_callable(self) -> bool {
        matches!(self, Kind::Method | Kind::Constructor | Kind::Function | Kind::Macro)
    }
}

/// Collects the files of a table, in order.
pub struct Builder<'a> {
    names: HashMap<Cow<'a, [u8]>, u32>,
    /// The records, with names numbered as they came.
    words: [Vec<u32>; 6],
    /// Name, and the two words.
    refs: Vec<(u32, u32, u32)>,
}

impl<'a> Builder<'a> {
    pub fn new() -> Self {
        Builder { names: HashMap::new(), words: Default::default(), refs: Vec::new() }
    }

    fn name(&mut self, text: impl Into<Cow<'a, [u8]>>) -> u32 {
        let next = self.names.len() as u32;
        *self.names.entry(text.into()).or_insert(next)
    }

    /// Adds a file. `language` is `None` for one that is no source file, and
    /// `parsed` for one that is left out.
    pub fn file(&mut self, language: Option<usize>, text: &'a [u8], parsed: Option<&Parsed>) {
        let file = (self.words[FILES].len() / SIZES[FILES]) as u32;
        let first = (self.words[DECLS].len() / SIZES[DECLS]) as u32;
        let mut package = NONE;
        let mut flags = language.map_or(0, |l| l as u32 + 1);
        if let Some(p) = parsed {
            flags |= if p.partial { PARTIAL } else { 0 };
            package = p.package.clone().map_or(NONE, |r| self.name(&text[r]));
            for d in &p.decls {
                let name = self.name(&text[d.name.clone()]);
                let parent = match &d.owner {
                    // With all that is around it: `acme::shop::Till` for `void Till::ring()` in a namespace.
                    Some(owner) => match p.around(text, d) {
                        all if all.len() > 1 => OWNER | self.name(all.join(&b"::"[..])),
                        _ => OWNER | self.name(&text[owner.clone()]),
                    },
                    None if d.parent == NONE => NONE,
                    None => first + d.parent,
                };
                let at = [d.name.start, d.signature.start, d.signature.end].map(|n| n as u32);
                self.words[DECLS].extend([name, parent, at[0], at[1], at[2], d.kind as u32 | d.flags, d.range.end as u32]);
            }
            for r in &p.refs {
                let name = self.name(&text[r.name.clone()]);
                let around = if r.parent == NONE { IN_FILE | file } else { first + r.parent };
                self.refs.push((name, (r.kind as u32) << OFFSET_BITS | r.name.start as u32, around));
            }
            for i in &p.imports {
                // `<a/b.h>` and `"b.h"`; no other path begins so.
                let path = &text[i.path.clone()];
                let quoted = matches!(path.first(), Some(b'<' | b'"')) && path.len() > 1;
                let name = self.name(if quoted { &path[1..path.len() - 1] } else { path });
                let flags = if i.wildcard { WILDCARD } else { 0 } | if i.is_static { STATIC } else { 0 };
                self.words[IMPORTS].extend([name, flags]);
            }
        } else if language.is_some() {
            flags |= LEFT_OUT;
        }
        let ends = [DECLS, IMPORTS].map(|s| (self.words[s].len() / SIZES[s]) as u32);
        self.words[FILES].extend([package, ends[0], ends[1], flags]);
    }

    pub fn encode(mut self) -> Vec<u8> {
        let mut sorted: Vec<(&[u8], u32)> = self.names.iter().map(|(t, n)| (&t[..], *n)).collect();
        sorted.sort_unstable();
        let mut place = vec![0; sorted.len()];
        sorted.iter().enumerate().for_each(|(new, (_, old))| place[*old as usize] = new as u32);
        for (section, size) in [(FILES, SIZES[FILES]), (DECLS, SIZES[DECLS]), (IMPORTS, SIZES[IMPORTS])] {
            for record in self.words[section].chunks_exact_mut(size).filter(|r| r[0] != NONE) {
                record[0] = place[record[0] as usize];
            }
        }
        for d in self.words[DECLS].chunks_exact_mut(SIZES[DECLS]).filter(|d| d[1] != NONE && d[1] & OWNER != 0) {
            d[1] = OWNER | place[(d[1] & !OWNER) as usize];
        }
        // By name; within one, in the order of the files.
        let mut named: Vec<(u32, u32)> =
            self.words[DECLS].chunks_exact(SIZES[DECLS]).enumerate().map(|(i, d)| (d[0], i as u32)).collect();
        named.sort_unstable();
        self.refs.iter_mut().for_each(|r| r.0 = place[r.0 as usize]);
        self.refs.sort_by_key(|r| r.0);

        let mut text = Vec::new();
        let (mut d, mut r) = (0, 0);
        for (i, (name, _)) in sorted.iter().enumerate() {
            d += named[d..].iter().take_while(|n| n.0 == i as u32).count();
            r += self.refs[r..].iter().take_while(|n| n.0 == i as u32).count();
            self.words[NAMES].extend([text.len(), name.len(), d, r].map(|n| n as u32));
            text.extend_from_slice(name);
            text.push(b'\n');
        }
        self.words[NAMED] = named.iter().map(|n| n.1).collect();
        self.words[REFS] = self.refs.iter().flat_map(|r| [r.1, r.2]).collect();

        let mut out = Vec::with_capacity(HEADER + self.words.iter().map(|w| w.len() * 4).sum::<usize>() + text.len());
        // `named` has as many records as `decls`.
        let counts = [FILES, NAMES, DECLS, REFS, IMPORTS].map(|s| (self.words[s].len() / SIZES[s]) as u64);
        for n in [MAGIC, *FINGERPRINT].into_iter().chain(counts).chain([text.len() as u64]) {
            out.extend_from_slice(&n.to_le_bytes());
        }
        self.words.iter().flatten().for_each(|n| out.extend_from_slice(&n.to_le_bytes()));
        out.extend_from_slice(&text);
        out
    }
}

enum Bytes {
    Mapped(Mmap),
    Memory(Vec<u8>),
}

pub struct Table {
    bytes: Bytes,
    /// Records in each section, and where it begins.
    counts: [usize; 6],
    starts: [usize; 6],
    text: usize,
    damaged: AtomicBool,
}

pub struct FileRecord {
    package: u32,
    /// `None` for a file that is no source file.
    pub language: Option<usize>,
    pub flags: u32,
    pub decls: Range<usize>,
    pub imports: Range<usize>,
}

#[derive(Clone, Copy)]
pub struct DeclRecord {
    pub name: u32,
    pub parent: Option<usize>,
    /// Instead of a parent: the name of the type that it belongs to.
    pub owner: Option<usize>,
    pub name_start: usize,
    pub signature: (usize, usize),
    pub kind: Kind,
    pub flags: u32,
    /// Of the whole declaration, with its body.
    pub end: usize,
}

/// What a reference is in.
#[derive(Clone, Copy)]
pub enum Around {
    Decl(usize),
    File(usize),
}

pub struct RefRecord {
    pub kind: RefKind,
    pub start: usize,
    pub around: Around,
}

impl Table {
    pub fn open(path: &Path) -> io::Result<Table> {
        Table::new(Bytes::Mapped(crate::index::map(path)?))
    }

    pub fn from_memory(bytes: Vec<u8>) -> io::Result<Table> {
        Table::new(Bytes::Memory(bytes))
    }

    fn new(bytes: Bytes) -> io::Result<Table> {
        let mut table = Table { bytes, counts: [0; 6], starts: [0; 6], text: 0, damaged: AtomicBool::new(false) };
        let bad = || io::Error::new(io::ErrorKind::InvalidData, "damaged or foreign symbols");
        let header = table.all().get(..HEADER).ok_or_else(bad)?;
        let word = |i: usize| u64::from_le_bytes(header[i * 8..i * 8 + 8].try_into().unwrap_or_default());
        let len = table.all().len() as u64;
        if word(0) != MAGIC || word(1) != *FINGERPRINT || (2..8).any(|i| word(i) > len) {
            return Err(bad());
        }
        let n = |i: usize| word(i) as usize;
        let (counts, text) = ([n(2), n(3), n(4), n(4), n(5), n(6)], n(7));
        let mut at = HEADER;
        for s in 0..6 {
            table.starts[s] = at;
            at += counts[s] * SIZES[s] * 4;
        }
        if (at + text) as u64 != len {
            return Err(bad());
        }
        (table.counts, table.text) = (counts, at);
        Ok(table)
    }

    fn all(&self) -> &[u8] {
        match &self.bytes {
            Bytes::Mapped(m) => m,
            Bytes::Memory(v) => v,
        }
    }

    /// Whether a record pointed out of its section: the answer is not to be
    /// used, and the file is to be written anew.
    pub fn damaged(&self) -> bool {
        self.damaged.load(Ordering::Relaxed)
    }

    /// For what only the reader can see: that it does not belong to its shard.
    pub fn mark_damaged(&self) {
        self.damage(());
    }

    fn damage<T>(&self, value: T) -> T {
        self.damaged.store(true, Ordering::Relaxed);
        value
    }

    /// One word of a record; 0 for a record that does not exist.
    fn word(&self, section: usize, i: usize, word: usize) -> u32 {
        if i >= self.counts[section] {
            return self.damage(0);
        }
        let at = self.starts[section] + (i * SIZES[section] + word) * 4;
        self.all().get(at..at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// The records that `end` words of a section divide up.
    fn range(&self, section: usize, i: usize, word: usize, of: usize) -> Range<usize> {
        let start = if i == 0 { 0 } else { self.word(section, i - 1, word) as usize };
        let end = self.word(section, i, word) as usize;
        if start > end || end > self.counts[of] { self.damage(0..0) } else { start..end }
    }

    pub fn files(&self) -> usize {
        self.counts[FILES]
    }
    pub fn names(&self) -> usize {
        self.counts[NAMES]
    }
    pub fn decls(&self) -> usize {
        self.counts[DECLS]
    }
    pub fn refs(&self) -> usize {
        self.counts[REFS]
    }

    pub fn file(&self, i: usize) -> FileRecord {
        let flags = self.word(FILES, i, 3);
        let language = match (flags & 0xff) as usize {
            0 => None,
            l if l <= LANGUAGES.len() => Some(l - 1),
            _ => self.damage(None),
        };
        FileRecord {
            package: self.word(FILES, i, 0),
            language,
            flags,
            decls: self.range(FILES, i, 1, DECLS),
            imports: self.range(FILES, i, 2, IMPORTS),
        }
    }

    pub fn package(&self, file: &FileRecord) -> Option<&[u8]> {
        (file.package != NONE).then(|| self.name(file.package as usize))
    }

    pub fn name(&self, i: usize) -> &[u8] {
        let start = self.text + self.word(NAMES, i, 0) as usize;
        let end = start + self.word(NAMES, i, 1) as usize;
        self.all().get(start..end).unwrap_or_else(|| self.damage(&[]))
    }

    /// Runs of names, for `matching` on many threads.
    pub fn runs(&self) -> Vec<Range<usize>> {
        const RUN: usize = 8192;
        (0..self.names()).step_by(RUN).map(|a| a..(a + RUN).min(self.names())).collect()
    }

    /// The names of a run that a matcher for lines finds. Only imports and packages, which
    /// are not searched so, can have a line break inside.
    pub fn matching(&self, run: Range<usize>, matcher: &impl Matcher) -> Vec<usize> {
        let start = |i: usize| self.word(NAMES, i, 0) as usize;
        let end = if run.end < self.names() { start(run.end) } else { self.all().len() - self.text };
        let mut found = Vec::new();
        let (mut next, mut at) = (run.start, start(run.start));
        let Some(text) = self.all()[self.text..].get(..end) else { return self.damage(found) };
        while next < run.end {
            if at >= end || (next > run.start && at <= start(next - 1)) {
                return self.damage(found);
            }
            let Ok(Some(m)) = matcher.find_at(text, at) else { break };
            // The last name that does not begin after the match; often the next one.
            let (mut lo, mut hi) = (next, run.end);
            if lo + 1 < hi && start(lo + 1) > m.start() {
                hi = lo + 1;
            }
            while lo + 1 < hi {
                let mid = (lo + hi) / 2;
                if start(mid) <= m.start() { lo = mid } else { hi = mid }
            }
            found.push(lo);
            next = lo + 1;
            at = if next < run.end { start(next) } else { end };
        }
        found
    }

    /// The first name that is not before `text`.
    pub fn lower_bound(&self, text: &[u8]) -> usize {
        let (mut lo, mut hi) = (0, self.names());
        while lo < hi {
            let mid = (lo + hi) / 2;
            if self.name(mid) < text { lo = mid + 1 } else { hi = mid }
        }
        lo
    }

    pub fn find(&self, text: &[u8]) -> Option<usize> {
        let i = self.lower_bound(text);
        (i < self.names() && self.name(i) == text).then_some(i)
    }

    /// The declarations with a name.
    pub fn named(&self, name: usize) -> impl Iterator<Item = usize> {
        self.range(NAMES, name, 2, NAMED).map(|i| self.word(NAMED, i, 0) as usize)
    }

    /// The references by a name.
    pub fn refs_to(&self, name: usize) -> impl Iterator<Item = RefRecord> {
        self.range(NAMES, name, 3, REFS).map(|i| {
            let (what, around) = (self.word(REFS, i, 0), self.word(REFS, i, 1));
            let kind = RefKind::number(what >> OFFSET_BITS).unwrap_or_else(|| self.damage(RefKind::Other));
            let place = (around & !IN_FILE) as usize;
            let around = if around & IN_FILE == 0 { Around::Decl(place) } else { Around::File(place) };
            RefRecord { kind, start: (what & ((1 << OFFSET_BITS) - 1)) as usize, around }
        })
    }

    pub fn decl(&self, i: usize) -> DeclRecord {
        let w = |n: usize| self.word(DECLS, i, n);
        let parent = match w(1) {
            NONE => None,
            p if p & OWNER != 0 => None,
            // A parent comes first, so a walk up always ends.
            p if (p as usize) < i => Some(p as usize),
            _ => self.damage(None),
        };
        DeclRecord {
            name: w(0),
            parent,
            owner: Some(w(1)).filter(|p| *p != NONE && p & OWNER != 0).map(|p| (p & !OWNER) as usize),
            name_start: w(2) as usize,
            signature: (w(3) as usize, w(4) as usize),
            kind: Kind::number(w(5) & 0xff).unwrap_or_else(|| self.damage(Kind::Class)),
            flags: w(5),
            end: w(6) as usize,
        }
    }

    /// The file of a declaration.
    pub fn file_of(&self, decl: usize) -> usize {
        let (mut lo, mut hi) = (0, self.files());
        while lo < hi {
            let mid = (lo + hi) / 2;
            if self.word(FILES, mid, 1) as usize <= decl { lo = mid + 1 } else { hi = mid }
        }
        if lo < self.files() { lo } else { self.damage(0) }
    }

    /// The path and the flags of an import.
    pub fn import(&self, i: usize) -> (&[u8], u32) {
        (self.name(self.word(IMPORTS, i, 0) as usize), self.word(IMPORTS, i, 1))
    }
}

/// A pattern whose anchors are the ends of a line, and so of a name, however they are written: `\A`, or `^` after `(?-m)`.
fn anchored(pattern: &str) -> Option<String> {
    use regex_syntax::ast::{self, Ast, AssertionKind};
    #[derive(Default)]
    struct Anchors(Vec<(Range<usize>, &'static str)>);
    impl ast::Visitor for Anchors {
        type Output = Self;
        type Err = ();
        fn finish(self) -> Result<Self, ()> {
            Ok(self)
        }
        fn visit_pre(&mut self, ast: &Ast) -> Result<(), ()> {
            if let Ast::Assertion(a) = ast {
                let line = match a.kind {
                    AssertionKind::StartText | AssertionKind::StartLine => "(?m:^)",
                    AssertionKind::EndText | AssertionKind::EndLine => "(?m:$)",
                    _ => return Ok(()),
                };
                self.0.push((a.span.start.offset..a.span.end.offset, line));
            }
            Ok(())
        }
    }
    let tree = ast::parse::Parser::new().parse(pattern).ok()?;
    let anchors = ast::visit(&tree, Anchors::default()).ok()?.0;
    let mut out = pattern.to_string();
    anchors.into_iter().rev().for_each(|(at, line)| out.replace_range(at, line));
    Some(out)
}

/// A matcher for `Table::matching`: `^` and `$` are the ends of a name.
pub fn matcher(pattern: &str, ignore_case: bool) -> Result<RegexMatcher, String> {
    // An error is about the pattern as it was given.
    let pattern = &anchored(pattern).unwrap_or_else(|| pattern.into());
    let mut builder = RegexMatcherBuilder::new();
    builder.case_insensitive(ignore_case).multi_line(true).line_terminator(Some(b'\n'));
    builder.build(pattern).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::super::extract::Extractor;
    use super::*;

    const FILES: [(Option<usize>, &str); 4] = [
        (Some(0), "package a.b; import a.c.D; class A { int x; void f() { g(); } } class B extends A {}"),
        (None, ""),
        (Some(1), "#include <x/y.h>\nint g(void); int g(void) { return x; }"),
        (Some(0), "package a.b; class C { D g() { return new D(); } }"),
    ];

    fn encoded() -> Vec<u8> {
        let mut b = Builder::new();
        for (language, text) in FILES {
            let parsed = language.and_then(|l| Extractor::default().parse(l, text.as_bytes()));
            b.file(language, text.as_bytes(), parsed.as_ref());
        }
        b.encode()
    }

    #[test]
    fn a_regex_over_all_names_finds_what_it_finds_in_each() {
        let mut b = Builder::new();
        let text: String = (0..20_000).map(|i| format!("int v{i}, {}x{};", ["A", "b_", "Zz"][i % 3], i / 2)).collect();
        b.file(Some(1), text.as_bytes(), Extractor::default().parse(1, text.as_bytes()).as_ref());
        let t = Table::from_memory(b.encode()).unwrap();
        assert!(t.runs().len() > 2);
        for pattern in ["", "^v1", "99$", "^Ax12$", "x.*7", "$", "^", "[^v]9", "b_|Z", "none", r"\Av1", r"99\z", r"\AAx12\z", "(?-m)^v1", "(?-m:99$)", r"(?x) \A v1", r"[\^$]|\^", r"(?s)\Av.*\z", "(?i)^zZX5", "\\bv10\\b", "\\s"] {
            let lines = matcher(pattern, false).unwrap();
            let one = grep_regex::RegexMatcher::new(pattern).unwrap();
            let expected: Vec<usize> = (0..t.names()).filter(|n| one.is_match(t.name(*n)).unwrap()).collect();
            let found: Vec<usize> = t.runs().into_iter().flat_map(|r| t.matching(r, &lines)).collect();
            assert_eq!(found, expected, "{pattern}");
        }
        assert!(!t.damaged());
    }

    /// Reads all that a query can read.
    fn walk(t: &Table) -> Vec<String> {
        let mut out = Vec::new();
        for i in 0..t.files().min(100) {
            let f = t.file(i);
            out.push(format!("{i} {:?} {:?} {:?}", f.language, t.package(&f).map(String::from_utf8_lossy), f.decls));
            out.extend(f.imports.take(100).map(|i| String::from_utf8_lossy(t.import(i).0).into_owned()));
        }
        for n in 0..t.names().min(100) {
            let name = String::from_utf8_lossy(t.name(n)).into_owned();
            for d in t.named(n).take(100) {
                let mut up = Some(d);
                while let Some(i) = up {
                    let decl = t.decl(i);
                    out.push(format!("{name} {i} {:?} {:?} in {}", decl.kind, decl.signature, t.file_of(i)));
                    up = decl.parent;
                }
            }
            for r in t.refs_to(n).take(100) {
                let file = match r.around {
                    Around::Decl(d) => t.file_of(d),
                    Around::File(f) => f,
                };
                out.push(format!("{name} {:?} {} in {file}", r.kind, r.start));
            }
            t.find(name.as_bytes());
        }
        out
    }

    #[test]
    fn round_trip() {
        let t = Table::from_memory(encoded()).unwrap();
        let of = |name: &str| t.find(name.as_bytes()).map(|n| t.named(n).map(|d| (t.file_of(d), t.decl(d).kind)).collect::<Vec<_>>());
        assert_eq!(of("g"), Some(vec![(2, Kind::Function), (2, Kind::Function), (3, Kind::Method)]));
        assert_eq!(of("D"), Some(vec![]));
        assert_eq!(of("absent"), None);
        let uses: Vec<_> = t.refs_to(t.find(b"D").unwrap()).map(|r| (r.kind, r.start)).collect();
        assert_eq!(uses, [(RefKind::Import, 24), (RefKind::Type, 23), (RefKind::Call, 42)]);
        assert_eq!(t.package(&t.file(3)), Some(&b"a.b"[..]));
        assert_eq!(t.import(t.file(2).imports.start).0, b"x/y.h");
        walk(&t);
        assert!(!t.damaged());
    }

    /// Whatever is in the file, reading ends and does not crash; what points out of a section is noticed.
    #[test]
    fn damage() {
        let good = encoded();
        for len in 0..good.len() {
            assert!(Table::from_memory(good[..len].to_vec()).is_err());
        }
        let mut noticed = 0;
        for at in 0..good.len() {
            for value in [0, 1, 0x7f, 0xff] {
                let mut bad = good.clone();
                bad[at] = value;
                if let Ok(t) = Table::from_memory(bad) {
                    walk(&t);
                    noticed += usize::from(t.damaged());
                }
            }
        }
        assert!(noticed > 100, "{noticed}");
    }
}
