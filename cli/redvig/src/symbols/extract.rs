//! Reads the declarations and references of one source file with tree-sitter.
//!
//! The query of a language marks nodes; this turns the marks, in the order of
//! the text, into records. It holds no rules about any single language.

use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::{ControlFlow, Range};
use std::time::{Duration, Instant};

use tree_sitter::{ParseOptions, ParseState, Parser, QueryCursor, QueryCursorOptions, QueryCursorState, StreamingIterator};

use super::languages::{Capture, LANGUAGES};
use super::table::{Kind, NONE, RefKind};

/// Raise it when this file reads the same source in another way.
pub const VERSION: u32 = 4;

/// Larger files are generated tables: 59 of the 65 489 C files of Linux, with a
/// quarter of all its bytes.
pub const MAX_SIZE: usize = 2 * 1024 * 1024;
/// Error recovery on dense garbage takes time that grows with the square of its
/// length. Real files need at most 0.2 µs for a byte, so only garbage and a
/// stopped machine come near this limit; for the second case there is a second try.
const TIME: Duration = Duration::from_secs(2);
const TIME_PER_BYTE: Duration = Duration::from_micros(3);
/// Unfinished matches of the query at one time.
const MAX_MATCHES: u32 = 4096;

pub struct Decl {
    pub name: Range<usize>,
    pub kind: Kind,
    /// `BODY` and `PRIVATE`.
    pub flags: u32,
    /// An earlier declaration, or `NONE`.
    pub parent: u32,
    /// The name of the type around it, where that is not a parent.
    pub owner: Option<Range<usize>>,
    pub range: Range<usize>,
    /// Without annotations and body.
    pub signature: Range<usize>,
}

pub struct Ref {
    pub name: Range<usize>,
    pub kind: RefKind,
    /// The declaration around it, or `NONE`.
    pub parent: u32,
}

pub struct Import {
    pub path: Range<usize>,
    pub wildcard: bool,
    pub is_static: bool,
}

/// A parameter or a variable of a function.
pub struct Local {
    pub name: Range<usize>,
    /// Where the name means this variable.
    pub scope: Range<usize>,
}

#[derive(Default)]
pub struct Parsed {
    pub package: Option<Range<usize>>,
    pub imports: Vec<Import>,
    pub decls: Vec<Decl>,
    pub refs: Vec<Ref>,
    pub locals: Vec<Local>,
    /// The parser had to skip something.
    pub partial: bool,
}

/// A marked node: start, reversed end, pattern, and what it means.
type Mark = (usize, std::cmp::Reverse<usize>, usize, Capture);

/// Keeps the parser between files.
#[derive(Default)]
pub struct Extractor {
    parser: Parser,
    cursor: QueryCursor,
    marks: Vec<Mark>,
}

/// An open region around the current position.
struct Region {
    start: usize,
    end: usize,
    kind: Capture,
    /// Of a `Def`.
    decl: usize,
}

impl Extractor {
    /// `None` when the file is too large, or no text that the parser can handle.
    pub fn parse(&mut self, language: usize, text: &[u8]) -> Option<Parsed> {
        // A NUL byte: not a source file, or UTF-16.
        if text.len() > MAX_SIZE || text.contains(&0) {
            return None;
        }
        self.parse_in_time(language, text).or_else(|| self.parse_in_time(language, text))
    }

    fn parse_in_time(&mut self, language: usize, text: &[u8]) -> Option<Parsed> {
        let language = LANGUAGES.get(language)?;
        let compiled = language.compiled()?;
        let hidden = language.hidden(text);
        let source = text;
        let mut seen = Cow::Borrowed(text);
        for range in &hidden {
            seen.to_mut()[range.clone()].iter_mut().filter(|b| **b != b'\n').for_each(|b| *b = b' ');
        }
        let text = &seen[..];
        let end = Instant::now() + TIME + TIME_PER_BYTE * text.len() as u32;
        let go_on = || if Instant::now() > end { ControlFlow::Break(()) } else { ControlFlow::Continue(()) };
        self.parser.set_language(&compiled.language).ok()?;
        self.parser.reset();
        let mut progress = |_: &ParseState| go_on();
        let options = ParseOptions::new().progress_callback(&mut progress);
        let tree = self.parser.parse_with_options(&mut |at, _| text.get(at..).unwrap_or(&[]), None, Some(options))?;

        self.marks.clear();
        self.cursor.set_match_limit(MAX_MATCHES);
        let mut progress = |_: &QueryCursorState| go_on();
        let options = QueryCursorOptions::new().progress_callback(&mut progress);
        let mut matches = self.cursor.matches_with_options(&compiled.query, tree.root_node(), text, options);
        while let Some(m) = matches.next() {
            for c in m.captures() {
                let (mut start, mut end) = (c.node.start_byte(), c.node.end_byte());
                // The parser makes up a missing name: it has no text.
                if let Some(what) = compiled.captures[c.index as usize].filter(|_| start < end) {
                    // One name is one line of the table; `operator` can stand apart from its sign.
                    if matches!(what, Capture::Name(_) | Capture::Ref(..)) && text[start..end].contains(&b'\n') {
                        continue;
                    }
                    // A Kotlin name in backticks is the same name without them.
                    let name = matches!(what, Capture::Name(_) | Capture::Ref(..) | Capture::Local | Capture::Ignore);
                    if name && end - start > 2 && text[start] == b'`' && text[end - 1] == b'`' {
                        (start, end) = (start + 1, end - 1);
                    }
                    self.marks.push((start, std::cmp::Reverse(end), m.pattern_index, what));
                }
            }
        }
        drop(matches);
        if go_on().is_break() {
            return None;
        }
        // What was hidden is still a use of these names.
        let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
        for range in hidden {
            let mut at = range.start;
            for name in source[range].split_inclusive(|b| !word(*b)) {
                let end = at + name.iter().take_while(|b| word(**b)).count();
                if end > at && !source[at].is_ascii_digit() {
                    self.marks.push((at, std::cmp::Reverse(end), usize::MAX, Capture::Ref(RefKind::Other, true)));
                }
                at += name.len();
            }
        }
        let partial = tree.root_node().has_error() || self.cursor.did_exceed_match_limit();
        self.marks.sort_by_key(|m| (m.0, m.1, m.2));
        Some(read(&self.marks, source, partial))
    }
}

fn read(marks: &[Mark], text: &[u8], partial: bool) -> Parsed {
    let mut out = Parsed { partial, ..Parsed::default() };
    // A declaration without a name yet has the kind `None`.
    let mut decls: Vec<(Option<Kind>, Decl)> = Vec::new();
    let mut refs: Vec<(Ref, bool)> = Vec::new();
    let mut open: Vec<Region> = Vec::new();
    // The name that was read last: other patterns may mark it too.
    let mut last_name = 0..0;
    let mut private_names: Vec<usize> = Vec::new();
    for (start, end, _, capture) in marks {
        let (start, end) = (*start, end.0);
        while open.last().is_some_and(|r| r.end <= start) {
            open.pop();
        }
        let innermost = |of: fn(Capture) -> bool| open.iter().rev().find(|r| of(r.kind));
        let def = innermost(|k| k == Capture::Def).map(|r| r.decl);
        let parent = def.map_or(NONE, |d| d as u32);
        if matches!(capture, Capture::Name(_) | Capture::Local | Capture::Ref(..) | Capture::Ignore) {
            if last_name == (start..end) {
                continue;
            }
            last_name = start..end;
        }
        let mut local = |name: Range<usize>| {
            let scope = innermost(|k| matches!(k, Capture::Scope(_))).or(innermost(|k| k == Capture::Param));
            let begin = scope.filter(|r| r.kind == Capture::Scope(true)).map_or(name.start, |r| r.start);
            out.locals.push(Local { scope: begin..scope.map_or(text.len(), |r| r.end), name });
        };
        match capture {
            Capture::Def | Capture::Top | Capture::Outer => {
                let parent = match capture {
                    Capture::Top => NONE,
                    Capture::Outer => def.map_or(NONE, |d| decls[d].1.parent),
                    _ => parent,
                };
                let decl = Decl { name: 0..0, kind: Kind::Class, flags: 0, parent, owner: None, range: start..end, signature: start..end };
                decls.push((None, decl));
                open.push(Region { start, end, kind: Capture::Def, decl: decls.len() - 1 });
            }
            Capture::Param | Capture::Scope(_) | Capture::Skip => open.push(Region { start, end, kind: *capture, decl: 0 }),
            Capture::Name(kind) => {
                let region = innermost(|k| matches!(k, Capture::Def | Capture::Param));
                let Some(Region { kind: Capture::Def, decl, .. }) = region else {
                    local(start..end);
                    continue;
                };
                // A variable in a block is not a declaration that others can use.
                if *kind == Kind::Variable && innermost(|k| matches!(k, Capture::Scope(_))).is_some() {
                    local(start..end);
                    continue;
                }
                let (named, d) = &mut decls[*decl];
                if named.is_none() {
                    (*named, d.name) = (Some(*kind), start..end);
                } else {
                    // `int a, b;`
                    let (range, signature) = (d.range.clone(), d.signature.clone());
                    let flags = if private_names.contains(decl) { d.flags & !super::table::PRIVATE } else { d.flags };
                    let more = Decl { name: start..end, kind: *kind, flags, parent: d.parent, owner: d.owner.clone(), range, signature };
                    decls.push((Some(*kind), more));
                }
            }
            Capture::Local => local(start..end),
            Capture::Body => {
                if let Some((_, d)) = def.map(|d| &mut decls[d]) {
                    d.flags |= super::table::BODY;
                    d.signature.end = start.max(d.signature.start);
                }
            }
            Capture::Annotation => {
                if let Some((_, d)) = def.map(|d| &mut decls[d]).filter(|d| d.0.is_none()) {
                    d.signature.start = end;
                }
            }
            // A name that is private by its look: this name alone, of `Name, note string`.
            Capture::Private if last_name == (start..end) => {
                if let Some((i, (_, d))) = decls.iter_mut().enumerate().last().filter(|(_, (_, d))| d.name == last_name) {
                    d.flags |= super::table::PRIVATE;
                    private_names.push(i);
                }
            }
            Capture::Private => {
                if let Some((_, d)) = def.map(|d| &mut decls[d]) {
                    d.flags |= super::table::PRIVATE;
                }
            }
            Capture::Owner => {
                if let Some((_, d)) = def.map(|d| &mut decls[d]) {
                    d.owner = Some(start..end);
                }
            }
            Capture::Package => out.package = out.package.or(Some(start..end)),
            Capture::Path => out.imports.push(Import { path: start..end, wildcard: false, is_static: false }),
            Capture::Static => {
                // It stands before the path.
                out.imports.push(Import { path: 0..0, wildcard: false, is_static: true });
            }
            Capture::Wildcard => {
                if let Some(i) = out.imports.last_mut() {
                    i.wildcard = true;
                    // The last part of its path is a package.
                    let path = i.path.clone();
                    refs.pop_if(|r| r.0.kind == RefKind::Import && path.contains(&r.0.name.start));
                }
            }
            Capture::Ref(kind, member) => {
                let skip = *kind == RefKind::Other && open.iter().any(|r| r.kind == Capture::Skip);
                if !skip {
                    refs.push((Ref { name: start..end, kind: *kind, parent }, *member));
                }
            }
            Capture::Ignore => {}
        }
    }
    // `import static`: the word and the path are one import.
    let mut is_static = false;
    out.imports.retain_mut(|i| {
        let word = i.path.is_empty();
        i.is_static = is_static && !word;
        is_static = word;
        !word
    });

    // Leaves out what got no name; its children go to the declaration around it.
    // It can still say to which type they belong: `impl Shop { … }`.
    let mut place = Vec::with_capacity(decls.len());
    let mut owners: Vec<Option<Range<usize>>> = Vec::with_capacity(decls.len());
    for (kind, mut d) in decls {
        if d.owner.is_none() && d.parent != NONE {
            d.owner = owners[d.parent as usize].clone();
        }
        owners.push(d.owner.clone().filter(|_| kind.is_none()));
        let parent = if d.parent == NONE { NONE } else { place[d.parent as usize] };
        if let Some(kind) = kind {
            (d.kind, d.parent) = (kind, parent);
            place.push(out.decls.len() as u32);
            out.decls.push(d);
        } else {
            place.push(parent);
        }
    }
    let mut hidden: HashMap<&[u8], Vec<&Range<usize>>> = HashMap::new();
    for l in &out.locals {
        hidden.entry(&text[l.name.clone()]).or_default().push(&l.scope);
    }
    for (mut r, member) in refs {
        let is_local = || hidden.get(&text[r.name.clone()]).is_some_and(|s| s.iter().any(|s| s.contains(&r.name.start)));
        if member || !is_local() {
            r.parent = if r.parent == NONE { NONE } else { place[r.parent as usize] };
            out.refs.push(r);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use rayon::prelude::*;

    use super::super::table::{BODY, PRIVATE};
    use super::*;
    use std::fmt::Write;

    /// Everything that was read, as text.
    fn dump(language: usize, source: &str) -> String {
        let p = Extractor::default().parse(language, source.as_bytes()).unwrap();
        let text = |r: &Range<usize>| &source[r.clone()];
        let line = |at: usize| source[..at].matches('\n').count() + 1;
        let qualified = |mut i: u32| {
            let mut names = vec![];
            while i != NONE {
                let d = &p.decls[i as usize];
                names.insert(0, text(&d.name));
                names.splice(0..0, d.owner.as_ref().map(text));
                i = if d.owner.is_some() { NONE } else { d.parent };
            }
            names.join(".")
        };
        let mut out = format!("package {:?}, partial {}\n", p.package.as_ref().map(text), p.partial);
        for i in &p.imports {
            let marks = [(i.is_static, " static"), (i.wildcard, " all")].map(|(on, mark)| if on { mark } else { "" });
            writeln!(out, "import {}{}", text(&i.path), marks.concat()).unwrap();
        }
        for (i, d) in p.decls.iter().enumerate() {
            let marks = [(BODY, " body"), (PRIVATE, " private")].map(|(flag, mark)| if d.flags & flag != 0 { mark } else { "" });
            let signature = text(&d.signature).split_whitespace().collect::<Vec<_>>().join(" ");
            let lines = format!("{}-{}", line(d.range.start), line(d.range.end));
            writeln!(out, "{lines} {} {}{}: {signature}", d.kind.text(), qualified(i as u32), marks.concat()).unwrap();
        }
        for r in &p.refs {
            writeln!(out, "{} {} {} in {:?}", line(r.name.start), r.kind.text(), text(&r.name), qualified(r.parent)).unwrap();
        }
        for l in &p.locals {
            writeln!(out, "{} local {} to {}", line(l.name.start), text(&l.name), line(l.scope.end)).unwrap();
        }
        out
    }

    /// The samples, one for each language. To take over a change on purpose, copy the printed text.
    #[test]
    fn samples() {
        macro_rules! sample {
            ($name:literal, $extension:literal) => {
                (
                    $name,
                    include_str!(concat!("../../testdata/symbols/", $name, ".", $extension)),
                    include_str!(concat!("../../testdata/symbols/", $name, ".txt")),
                )
            };
        }
        let samples = [
            sample!("java", "java"),
            sample!("c", "c"),
            sample!("go", "go"),
            sample!("python", "py"),
            sample!("javascript", "js"),
            sample!("rust", "rs"),
            sample!("typescript", "ts"),
            sample!("typescript-tsx", "tsx"),
            sample!("cpp", "cc"),
            sample!("kotlin", "kt"),
        ];
        assert!(samples.iter().map(|s| s.0.split('-').next().unwrap()).eq(LANGUAGES.iter().map(|l| l.name)));
        let mut wrong = String::new();
        for (language, (name, source, expected)) in samples.iter().enumerate() {
            // Git gives CRLF on Windows.
            let found = dump(language, &source.replace("\r\n", "\n"));
            if found != expected.replace("\r\n", "\n") {
                write!(wrong, "== {name}\n{found}").unwrap();
            }
        }
        assert!(wrong.is_empty(), "\n{wrong}");
    }

    /// Generated, long, and without a single `;`, but good.
    #[test]
    fn register_headers_are_read() {
        let text: String = (0..3000).map(|i| format!("#define REG_{i} (1 << 3)\n")).collect();
        let c = LANGUAGES.iter().position(|l| l.name == "c").unwrap();
        assert_eq!(Extractor::default().parse(c, text.as_bytes()).unwrap().decls.len(), 3000);
    }

    #[test]
    fn hard_files_end_soon() {
        let start = Instant::now();
        let many = 5_000;
        (0..LANGUAGES.len()).into_par_iter().for_each(|language| {
            for part in ["(", "{", "a<", "/*", "* | ", "*/ :", "\u{ff}#\\\n'\"", "@A \n switch", "\n ( } /* struct "] {
                Extractor::default().parse(language, format!("class A {{ {}", part.repeat(many)).as_bytes());
            }
            let nested = format!("class A {{ int a = {}1{}; }}", "(".repeat(many), ")".repeat(many));
            Extractor::default().parse(language, nested.as_bytes());
            assert!(Extractor::default().parse(language, &vec![b' '; MAX_SIZE + 1]).is_none());
            assert!(Extractor::default().parse(language, b"int a;\0").is_none());
            assert!(Extractor::default().parse(language, b"").is_some_and(|p| p.decls.is_empty()));
        });
        assert!(start.elapsed().as_secs() < 150, "{:?}", start.elapsed());
    }
}
