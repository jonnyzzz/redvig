//! Reads the declarations and references of one source file with tree-sitter.
//!
//! The query of a language marks nodes; this turns the marks, in the order of
//! the text, into records. It holds no rules about any single language.

use std::collections::HashMap;
use std::ops::{ControlFlow, Range};

use tree_sitter::{ParseOptions, Parser, QueryCursor, StreamingIterator};

use super::languages::{Capture, LANGUAGES};
use super::table::{Kind, NONE, RefKind};

/// Raise it when this file reads the same source in another way.
pub const VERSION: u32 = 1;

/// Larger files are generated tables: 59 of the 65 489 C files of Linux, with a
/// quarter of all its bytes.
pub const MAX_SIZE: usize = 2 * 1024 * 1024;
/// A limit in steps and not in seconds, so that a file gives the same symbols
/// on every machine. The parser reports each 100 operations.
const STEPS_PER_BYTE: usize = 1;
const FREE_STEPS: usize = 10_000;
/// Unfinished matches of the query at one time.
const MAX_MATCHES: u32 = 4096;

pub struct Decl {
    pub name: Range<usize>,
    pub kind: Kind,
    /// `BODY` and `PRIVATE`.
    pub flags: u32,
    /// An earlier declaration, or `NONE`.
    pub parent: u32,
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
    end: usize,
    kind: Capture,
    /// Of a `Def`.
    decl: usize,
}

impl Extractor {
    /// `None` when the file is too large or too complicated.
    pub fn parse(&mut self, language: usize, text: &[u8]) -> Option<Parsed> {
        // A NUL byte: not a source file, or UTF-16.
        if text.len() > MAX_SIZE || text.contains(&0) {
            return None;
        }
        let compiled = LANGUAGES.get(language)?.compiled()?;
        self.parser.set_language(&compiled.language).ok()?;
        self.parser.reset();
        let mut steps = FREE_STEPS + text.len() * STEPS_PER_BYTE;
        let mut progress = |_: &tree_sitter::ParseState| {
            steps = steps.saturating_sub(1);
            if steps == 0 { ControlFlow::Break(()) } else { ControlFlow::Continue(()) }
        };
        let options = ParseOptions::new().progress_callback(&mut progress);
        let tree = self.parser.parse_with_options(&mut |at, _| text.get(at..).unwrap_or(&[]), None, Some(options))?;

        self.marks.clear();
        self.cursor.set_match_limit(MAX_MATCHES);
        let mut matches = self.cursor.matches(&compiled.query, tree.root_node(), text);
        while let Some(m) = matches.next() {
            for c in m.captures() {
                let (start, end) = (c.node.start_byte(), c.node.end_byte());
                // The parser makes up a missing name: it has no text.
                if start < end {
                    self.marks.push((start, std::cmp::Reverse(end), m.pattern_index, compiled.captures[c.index as usize]));
                }
            }
        }
        let partial = tree.root_node().has_error() || self.cursor.did_exceed_match_limit();
        self.marks.sort_by_key(|m| (m.0, m.1, m.2));
        Some(read(&self.marks, text, partial))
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
            let scope = innermost(|k| k == Capture::Scope).or(innermost(|k| k == Capture::Param)).map_or(text.len(), |r| r.end);
            out.locals.push(Local { scope: name.start..scope, name });
        };
        match capture {
            Capture::Def => {
                let decl = Decl { name: 0..0, kind: Kind::Class, flags: 0, parent, range: start..end, signature: start..end };
                decls.push((None, decl));
                open.push(Region { end, kind: Capture::Def, decl: decls.len() - 1 });
            }
            Capture::Param | Capture::Scope | Capture::Skip => open.push(Region { end, kind: *capture, decl: 0 }),
            Capture::Name(kind) => {
                let region = innermost(|k| matches!(k, Capture::Def | Capture::Param));
                let Some(Region { kind: Capture::Def, decl, .. }) = region else {
                    local(start..end);
                    continue;
                };
                // A variable of a function is not a declaration that others can use.
                let mut up = decls[*decl].1.parent;
                while up != NONE && decls[up as usize].0.is_none() {
                    up = decls[up as usize].1.parent;
                }
                if *kind == Kind::Variable && up != NONE && decls[up as usize].0.is_some_and(Kind::is_callable) {
                    local(start..end);
                    continue;
                }
                let (named, d) = &mut decls[*decl];
                if named.is_none() {
                    (*named, d.name) = (Some(*kind), start..end);
                } else {
                    // `int a, b;`
                    let (range, signature) = (d.range.clone(), d.signature.clone());
                    let more = Decl { name: start..end, kind: *kind, flags: d.flags, parent: d.parent, range, signature };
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
            Capture::Private => {
                if let Some((_, d)) = def.map(|d| &mut decls[d]) {
                    d.flags |= super::table::PRIVATE;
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
                    refs.pop_if(|r| r.0.kind == RefKind::Import);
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
    let mut place = Vec::with_capacity(decls.len());
    for (kind, mut d) in decls {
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
