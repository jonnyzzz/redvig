//! Reads the declarations and references of one source file with tree-sitter.
//!
//! The query of a language marks nodes; this turns the marks, in the order of
//! the text, into records. It holds no rules about any single language.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::{ControlFlow, Range};
use std::time::{Duration, Instant};

use tree_sitter::{ParseOptions, ParseState, Parser, QueryCursor, QueryCursorOptions, QueryCursorState, StreamingIterator, Tree};

use super::languages::{Capture, LANGUAGES};
use super::table::{Kind, NONE, RefKind};

/// Raise it when this file, or the macros in languages.rs, read the same source in another way.
pub const VERSION: u32 = 14;

/// Larger files are generated tables: 59 of the 65 489 C files of Linux, with a
/// quarter of all its bytes.
pub const MAX_SIZE: usize = 2 * 1024 * 1024;
/// Error recovery on dense garbage takes time that grows with the square of its
/// length. Real files need at most 0.2 µs for a byte, so only garbage comes near this limit.
/// It is time of the processor: on a busy machine a file would else be left out of the index, and stay out.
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
    /// The name of the type around it, where that is not a parent, or the names of the namespaces: `a::b`.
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

/// What a name means by an import: `item` of the module `from`, or without one the module.
pub struct Binding {
    pub name: Range<usize>,
    pub item: Option<Range<usize>>,
    /// The parts of its path, as in `use a::{b::{c}}`.
    pub from: Vec<Range<usize>>,
}

/// A parameter or a variable of a function.
pub struct Local {
    pub name: Range<usize>,
    /// Where the name means this variable.
    pub scope: Range<usize>,
    /// The scope as a whole.
    region: (usize, usize),
    /// The declaration around it, or `NONE`.
    parent: u32,
}

#[derive(Default)]
pub struct Parsed {
    pub package: Option<Range<usize>>,
    pub imports: Vec<Import>,
    pub bindings: Vec<Binding>,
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

impl Parsed {
    /// The names around a declaration, from the outside in.
    pub fn around<'a>(&self, text: &'a [u8], decl: &Decl) -> Vec<&'a [u8]> {
        let mut out = Vec::new();
        let mut d = decl;
        loop {
            if let Some(owner) = &d.owner {
                out.extend(names(&text[owner.clone()]).into_iter().rev());
            }
            let Some(parent) = self.decls.get(d.parent as usize) else { break };
            d = parent;
            out.push(&text[d.name.clone()]);
        }
        out.reverse();
        out
    }
}

/// The names in `a::b`.
pub fn names(path: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut rest = path;
    while let Some(i) = rest.windows(2).position(|w| w == b"::") {
        out.push(rest[..i].trim_ascii());
        rest = &rest[i + 2..];
    }
    out.push(rest.trim_ascii());
    out
}

/// An open region around the current position.
struct Region {
    start: usize,
    end: usize,
    kind: Capture,
    /// Of a `Def`, or the number of a `Bind`.
    decl: usize,
}

/// The text without what the parser must not see.
fn blank<'a>(text: &'a [u8], hidden: &[Range<usize>]) -> Cow<'a, [u8]> {
    let mut seen = Cow::Borrowed(text);
    for range in hidden {
        seen.to_mut()[range.clone()].iter_mut().filter(|b| **b != b'\n').for_each(|b| *b = b' ');
    }
    seen
}

/// The text as the parser sees it: each byte of it is at its own place.
fn language_text<'a>(language: &super::languages::Language, text: &'a [u8], hidden: &[Range<usize>]) -> Cow<'a, [u8]> {
    let mut seen = blank(text, hidden);
    if language.name == "c" {
        for (at, byte) in super::kernel::system_calls(text) {
            seen.to_mut()[at] = byte;
        }
    }
    seen
}

/// When the work on a file is given up.
struct Limit {
    /// The clock is cheap to ask. The time of the processor is never ahead of it.
    clock: Instant,
    cpu: Duration,
}

impl Limit {
    fn new(text: &[u8]) -> Limit {
        let time = TIME + TIME_PER_BYTE * text.len() as u32;
        Limit { clock: Instant::now() + time, cpu: cpu_time() + time }
    }

    fn go_on(&self) -> ControlFlow<()> {
        if Instant::now() > self.clock && cpu_time() > self.cpu { ControlFlow::Break(()) } else { ControlFlow::Continue(()) }
    }
}

/// How long this thread has been running on a processor.
#[cfg(unix)]
fn cpu_time() -> Duration {
    #[repr(C)]
    struct Time {
        seconds: std::ffi::c_long,
        nanos: std::ffi::c_long,
    }
    unsafe extern "C" {
        fn clock_gettime(clock: i32, time: *mut Time) -> i32;
    }
    const THREAD: i32 = if cfg!(target_os = "macos") { 16 } else { 3 };
    let mut time = Time { seconds: 0, nanos: 0 };
    // SAFETY: both systems are 64-bit, where the two fields of `timespec` are of this type.
    unsafe { clock_gettime(THREAD, &mut time) };
    Duration::new(time.seconds as u64, time.nanos as u32)
}

#[cfg(windows)]
fn cpu_time() -> Duration {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThread() -> *mut std::ffi::c_void;
        fn GetThreadTimes(thread: *mut std::ffi::c_void, created: *mut [u32; 2], ended: *mut [u32; 2], kernel: *mut [u32; 2], user: *mut [u32; 2]) -> i32;
    }
    let (mut created, mut ended, mut kernel, mut user) = ([0; 2], [0; 2], [0; 2], [0; 2]);
    // SAFETY: a FILETIME is two u32, the low one first.
    unsafe { GetThreadTimes(GetCurrentThread(), &mut created, &mut ended, &mut kernel, &mut user) };
    let units = |[low, high]: [u32; 2]| u64::from(high) << 32 | u64::from(low);
    Duration::from_nanos((units(kernel) + units(user)) * 100)
}

impl Extractor {
    /// `None` when the file is too large, or no text that the parser can handle.
    pub fn parse(&mut self, language: usize, text: &[u8]) -> Option<Parsed> {
        // A NUL byte: not a source file, or UTF-16.
        if text.len() > MAX_SIZE || text.contains(&0) {
            return None;
        }
        self.parse_in_time(language, text)
    }

    /// The syntax tree of a file, or `None` as for [`Extractor::parse`].
    pub fn tree(&mut self, language: usize, text: &[u8]) -> Option<Tree> {
        if text.len() > MAX_SIZE || text.contains(&0) {
            return None;
        }
        let language = LANGUAGES.get(language)?;
        let seen = language_text(language, text, &language.hidden(text));
        let limit = Limit::new(text);
        self.read(&language.compiled()?.language, &seen, &|| limit.go_on())
    }

    fn read(&mut self, language: &tree_sitter::Language, text: &[u8], go_on: &dyn Fn() -> ControlFlow<()>) -> Option<Tree> {
        self.parser.set_language(language).ok()?;
        self.parser.reset();
        let mut progress = |_: &ParseState| go_on();
        let options = ParseOptions::new().progress_callback(&mut progress);
        self.parser.parse_with_options(&mut |at, _| text.get(at..).unwrap_or(&[]), None, Some(options))
    }

    fn parse_in_time(&mut self, language: usize, text: &[u8]) -> Option<Parsed> {
        let language = LANGUAGES.get(language)?;
        let compiled = language.compiled()?;
        let hidden = language.hidden(text);
        let source = text;
        let seen = language_text(language, text, &hidden);
        let text = &seen[..];
        let limit = Limit::new(text);
        let go_on = || limit.go_on();
        let tree = self.read(&compiled.language, text, &go_on)?;

        self.marks.clear();
        self.cursor.set_match_limit(MAX_MATCHES);
        let mut progress = |_: &QueryCursorState| go_on();
        let options = QueryCursorOptions::new().progress_callback(&mut progress);
        let mut matches = self.cursor.matches_with_options(&compiled.query, tree.root_node(), text, options);
        while let Some(m) = matches.next() {
            for c in m.captures() {
                let (mut start, mut end) = (c.node.start_byte(), c.node.end_byte());
                // The end of a line after `#undef NAME`.
                if !text[start..end].contains(&b'\n') {
                    end = start + text[start..end].trim_ascii_end().len();
                }
                // The parser makes up a missing name: it has no text.
                if let Some(what) = compiled.captures[c.index as usize].filter(|_| start < end) {
                    if what == Capture::Words {
                        for word in super::branches::words(&text[start..end]) {
                            let at = start + word.start..start + word.end;
                            self.marks.push((at.start, std::cmp::Reverse(at.end), usize::MAX, Capture::Ref(RefKind::Other, true)));
                        }
                        continue;
                    }
                    // One name is one line of the table; `operator` can stand apart from its sign.
                    if matches!(what, Capture::Name(_) | Capture::Ref(..)) && text[start..end].contains(&b'\n') {
                        continue;
                    }
                    // A Kotlin name in backticks is the same name without them.
                    let name = matches!(what, Capture::Name(_) | Capture::Ref(..) | Capture::Local | Capture::Ignore);
                    if name && end - start > 2 && text[start] == b'`' && text[end - 1] == b'`' {
                        (start, end) = (start + 1, end - 1);
                    }
                    // `@class` in C# is the name `class`.
                    if name && end - start > 1 && text[start] == b'@' {
                        start += 1;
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
                // `else` of an `#else` is no name.
                if end > at && !source[at].is_ascii_digit() && source[..at].trim_ascii_end().last() != Some(&b'#') {
                    self.marks.push((at, std::cmp::Reverse(end), usize::MAX, Capture::Ref(RefKind::Other, true)));
                }
                at += name.len();
            }
        }
        // The macro is still used where it was read as a type.
        if language.name == "c" {
            for (at, byte) in super::kernel::system_calls(source) {
                if byte == b'i' && (at == 0 || source[at - 1] == b'\n') {
                    let len = source[at..].iter().take_while(|b| word(**b)).count();
                    self.marks.push((at, std::cmp::Reverse(at + len), usize::MAX, Capture::Ref(RefKind::Call, true)));
                }
            }
        }
        let partial = tree.root_node().has_error() || self.cursor.did_exceed_match_limit();
        self.marks.sort_by_key(|m| (m.0, m.1, m.2));
        Some(read(&self.marks, source, partial, matches!(language.name, "c" | "cpp")))
    }
}

/// Where a name counts, the whole scope that says so, and whether it is a local there.
struct Meaning {
    range: Range<usize>,
    scope: (usize, usize),
    local: bool,
}

/// Whether what looks like a declaration of a function, up to its name, is none. `nested`: it stands in a block.
fn macro_call(text: &[u8], range: Range<usize>, nested: bool) -> bool {
    let line = text[..range.start].iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
    let head = &text[range];
    let word = |b: &u8| b.is_ascii_alphanumeric() || *b == b'_';
    let first = &head[..head.iter().take_while(|b| word(b)).count()];
    let name = &head[head.len() - head.iter().rev().take_while(|b| word(b)).count()..];
    let control = |name: &[u8]| ["if", "for", "while", "switch", "return", "else", "do", "sizeof", "goto", "break"].iter().any(|k| k.as_bytes() == name);
    if control(name) {
        return true;
    }
    // A type stands before the name. After an error, a macro and the next function can be one declaration for the parser:
    // `for_each_node(id) sum += id; } int next(void)`.
    let before = head[..head.len() - name.len()].trim_ascii_end();
    let untyped = before.is_empty() || before.ends_with(b")") || before.ends_with(b";") || before.ends_with(b"{") || before.ends_with(b"}");
    let types = ["typeof", "__typeof__", "__typeof", "decltype", "__attribute__", "alignas", "_Alignas", "_Atomic", "__declspec", "explicit", "noexcept"];
    // `#ifdef DEBUG` and then `free(id);`: the parser takes `DEBUG` for the type.
    let directive = before == first && text[line..].trim_ascii_start().starts_with(b"#");
    // A constructor in a class of C++ has nothing before its name either, but it is in no block.
    (nested && (directive || (untyped && !types.iter().any(|t| t.as_bytes() == first)))) || (untyped && control(first))
}

/// `macros`: the language has the preprocessor of C.
fn read(marks: &[Mark], text: &[u8], partial: bool, macros: bool) -> Parsed {
    let mut out = Parsed { partial, ..Parsed::default() };
    // A declaration without a name yet has the kind `None`.
    let mut decls: Vec<(Option<Kind>, Decl)> = Vec::new();
    let mut refs: Vec<(Ref, bool)> = Vec::new();
    let mut open: Vec<Region> = Vec::new();
    // The name that was read last: other patterns may mark it too.
    let mut last_name = 0..0;
    // The `Bind` around it, the path, the item, and the name.
    let mut binds: Vec<(Option<usize>, [Option<Range<usize>>; 3])> = Vec::new();
    let mut private_names: Vec<usize> = Vec::new();
    let mut packages: Vec<Range<usize>> = Vec::new();
    let mut outside: Vec<((usize, usize), Range<usize>)> = Vec::new();
    // Names that are not of a scope, although it declares them, and whether they are then global.
    let mut foreign: HashMap<((usize, usize), &[u8]), bool> = HashMap::new();
    for (start, end, pattern, capture) in marks {
        let (start, end) = (*start, end.0);
        while open.last().is_some_and(|r| r.end <= start) {
            open.pop();
        }
        let innermost = |of: fn(Capture) -> bool| open.iter().rev().find(|r| of(r.kind));
        let def = innermost(|k| k == Capture::Def).map(|r| r.decl);
        let parent = def.map_or(NONE, |d| d as u32);
        // The scope around the first `i` regions.
        let scope_of = |i: usize| {
            let scope = open[..i].iter().rev().find(|r| matches!(r.kind, Capture::Scope(_) | Capture::Members));
            scope.map(|r| (r.start, r.end))
        };
        if matches!(capture, Capture::Name(_) | Capture::Local | Capture::Ref(..) | Capture::Ignore) {
            if last_name == (start..end) {
                continue;
            }
            last_name = start..end;
        }
        let block = if innermost(|k| k == Capture::Hoisted).is_some() {
            innermost(|k| k == Capture::Function)
        } else {
            innermost(|k| matches!(k, Capture::Scope(_) | Capture::Members)).filter(|r| r.kind != Capture::Members)
        };
        let mut local = |name: Range<usize>| {
            // Outside of all scopes, other files can use it.
            let assigned = innermost(|k| matches!(k, Capture::Assigned | Capture::Scope(_))).is_some_and(|r| r.kind == Capture::Assigned);
            let Some(scope) = block.filter(|_| !assigned).or(innermost(|k| k == Capture::Param)) else {
                return refs.push((Ref { name, kind: RefKind::Other, parent }, false));
            };
            let after = innermost(|k| matches!(k, Capture::After | Capture::Scope(_))).filter(|r| r.kind == Capture::After);
            let begin = if scope.kind == Capture::Scope(true) { scope.start } else { after.map_or(name.start, |r| r.end) };
            out.locals.push(Local { scope: begin..scope.end.max(begin), region: (scope.start, scope.end), parent, name });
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
            Capture::Outside => outside.extend(scope_of(open.len()).map(|scope| (scope, start..end))),
            Capture::Global | Capture::Nonlocal => {
                let scope = scope_of(open.len()).map(|scope| (scope, &text[start..end]));
                foreign.extend(scope.map(|s| (s, *capture == Capture::Global)));
            }
            Capture::Use => refs.push((Ref { name: start..end, kind: RefKind::Other, parent }, true)),
            Capture::Param | Capture::Scope(_) | Capture::Members | Capture::Assigned | Capture::After | Capture::Hoisted | Capture::Function | Capture::Parts | Capture::Doubt | Capture::Skip => open.push(Region { start, end, kind: *capture, decl: 0 }),
            Capture::Name(kind) => {
                let region = innermost(|k| matches!(k, Capture::Def | Capture::Param));
                let Some(Region { kind: Capture::Def, decl, .. }) = region else {
                    local(start..end);
                    continue;
                };
                if innermost(|k| matches!(k, Capture::Assigned | Capture::Scope(_) | Capture::Def)).is_some_and(|r| r.kind == Capture::Assigned) {
                    local(start..end);
                    continue;
                }
                // A variable in a block is not a declaration that others can use.
                if *kind == Kind::Variable && block.is_some() {
                    local(start..end);
                    continue;
                }
                // `def f` in a function, where `f = None` may stand too: `f` is then a use of the declaration.
                if let Some(scope) = open.iter().position(|r| r.kind == Capture::Def && r.decl == *decl).and_then(scope_of) {
                    foreign.insert((scope, &text[start..end]), true);
                }
                let (named, d) = &mut decls[*decl];
                // `for_each_node(id) free(id);` in a function: a macro and a call, and after an error `if (…)`.
                let nested = || open.iter().any(|r| matches!(r.kind, Capture::Scope(_)) && r.start < d.range.start);
                if macros && *kind == Kind::Function && macro_call(text, d.range.start..end, nested()) {
                    refs.push((Ref { name: start..end, kind: RefKind::Call, parent: d.parent }, true));
                    continue;
                }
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
            Capture::Bind => {
                binds.push((innermost(|k| k == Capture::Bind).map(|r| r.decl), [None, None, None]));
                open.push(Region { start, end, kind: *capture, decl: binds.len() - 1 });
            }
            Capture::BindFrom | Capture::BindItem | Capture::BindName => {
                let which = [Capture::BindFrom, Capture::BindItem, Capture::BindName].iter().position(|c| c == capture);
                if let (Some(r), Some(which)) = (innermost(|k| k == Capture::Bind), which) {
                    binds[r.decl].1[which] = Some(start..end);
                }
            }
            Capture::BindPath => {
                if let (Some(r), Some(dot)) = (innermost(|k| k == Capture::Bind), text[start..end].iter().rposition(|b| *b == b'.')) {
                    let bind = &mut binds[r.decl].1;
                    (bind[0], bind[1]) = (Some(start..start + dot), Some(start + dot + 1..end));
                }
            }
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
            Capture::Owner(whole) => {
                // `a::b` in `namespace a::b::c`.
                let last = text[start..end].windows(2).rposition(|w| w == b"::").map_or(end, |i| start + i);
                if let Some((_, d)) = def.map(|d| &mut decls[d]) {
                    d.owner = Some(start..if *whole { last } else { end });
                }
            }
            Capture::Package => packages.push(start..end),
            Capture::Path(named) => {
                out.imports.push(Import { path: start..end, wildcard: false, is_static: false });
                let last = start + text[start..end].iter().rposition(|b| *b == b'/').map_or(0, |i| i + 1);
                if *named && last < end {
                    refs.push((Ref { name: last..end, kind: RefKind::Path, parent }, true));
                }
            }
            Capture::Static => {
                // It stands before the path.
                out.imports.push(Import { path: 0..0, wildcard: false, is_static: true });
            }
            Capture::Wildcard => {
                let is_static = out.imports.iter().rev().nth(1).is_some_and(|i| i.path.is_empty());
                if let Some(i) = out.imports.last_mut() {
                    i.wildcard = true;
                    let path = i.path.clone();
                    // `a.b` in `import a.b.*` can be a package.
                    let last = refs.last_mut().filter(|r| r.0.kind == RefKind::Import && path.contains(&r.0.name.start));
                    if let Some((last, _)) = last.filter(|_| !is_static) {
                        last.kind = RefKind::Path;
                    }
                }
            }
            Capture::Ref(kind, member) => {
                // What the parser did not understand can be inside of anything.
                let skip = *kind == RefKind::Other && *pattern != usize::MAX && open.iter().any(|r| r.kind == Capture::Skip);
                let part = *kind == RefKind::Other && innermost(|k| k == Capture::Parts).is_some();
                if !skip {
                    let kind = if part { RefKind::Path } else { *kind };
                    refs.push((Ref { name: start..end, kind, parent }, *member || part || innermost(|k| k == Capture::Doubt).is_some()));
                }
                // An import in a function: what it names is no variable of that function.
                if *kind == RefKind::Import && let Some(scope) = scope_of(open.len()) {
                    foreign.insert((scope, &text[start..end]), true);
                }
            }
            Capture::Ignore | Capture::Words => {}
        }
    }
    for (up, [from, item, name]) in &binds {
        let Some(name) = name.clone().or(item.clone()) else { continue };
        let ups = std::iter::successors(up.map(|i| &binds[i]), |b| b.0.map(|i| &binds[i]));
        let mut from: Vec<_> = from.iter().chain(ups.filter_map(|b| b.1[0].as_ref())).cloned().collect();
        from.reverse();
        if !from.is_empty() {
            out.bindings.push(Binding { name, item: item.clone(), from });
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

    // Several namespaces in a C# file: then none is that of the file, and each is a part of the names in it.
    let of_package = |d: &Decl| d.owner.as_ref().is_some_and(|o| packages.contains(o));
    let several = packages.iter().any(|p| text[p.clone()] != text[packages[0].clone()]) && decls.iter().any(|(_, d)| of_package(d));
    if !several {
        out.package = packages.first().cloned();
        decls.iter_mut().filter(|(_, d)| of_package(d)).for_each(|(_, d)| d.owner = None);
    }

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
    // What a scope declares as foreign is a use there, and not a local.
    out.locals.retain(|l| {
        let own = !foreign.contains_key(&(l.region, &text[l.name.clone()]));
        if !own {
            refs.push((Ref { name: l.name.clone(), kind: RefKind::Other, parent: l.parent }, false));
        }
        own
    });
    let mut holes: HashMap<(usize, usize), Vec<Range<usize>>> = HashMap::new();
    outside.into_iter().for_each(|(scope, hole)| holes.entry(scope).or_default().push(hole));
    let mut meanings: HashMap<&[u8], Vec<Meaning>> = HashMap::new();
    for l in &out.locals {
        let meaning = Meaning { range: l.scope.clone(), scope: l.region, local: true };
        meanings.entry(&text[l.name.clone()]).or_default().push(meaning);
    }
    for ((scope, name), _) in foreign.iter().filter(|f| *f.1) {
        if let Some(all) = meanings.get_mut(name) {
            all.push(Meaning { range: scope.0..scope.1, scope: *scope, local: false });
        }
    }
    let is_local = |name: &Range<usize>| {
        let counts = |m: &&Meaning| {
            let outside = holes.get(&m.scope).is_some_and(|h| h.iter().any(|h| h.contains(&name.start)));
            m.range.contains(&name.start) && !outside
        };
        let all = meanings.get(&text[name.clone()]);
        // The innermost scope decides.
        all.and_then(|all| all.iter().filter(counts).min_by_key(|m| m.scope.1 - m.scope.0)).is_some_and(|m| m.local)
    };
    let mut seen = HashSet::new();
    for (mut r, member) in refs {
        if (member || !is_local(&r.name)) && seen.insert(r.name.start) {
            r.parent = if r.parent == NONE { NONE } else { place[r.parent as usize] };
            out.refs.push(r);
        }
    }
    out.refs.sort_by_key(|r| r.name.start);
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
        let qualified = |i: u32| {
            let Some(d) = p.decls.get(i as usize) else { return String::new() };
            let names = p.around(source.as_bytes(), d).into_iter().map(|n| std::str::from_utf8(n).unwrap());
            names.chain([text(&d.name)]).collect::<Vec<_>>().join(".")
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
            sample!("csharp", "cs"),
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
    fn waiting_does_not_count() {
        let start = cpu_time();
        std::thread::sleep(Duration::from_millis(300));
        assert!(cpu_time() - start < Duration::from_millis(100));
        let clock = Instant::now();
        while cpu_time() - start < Duration::from_millis(200) {
            assert!(clock.elapsed() < Duration::from_secs(60));
        }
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
