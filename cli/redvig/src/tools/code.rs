//! `code`: search by the shape of the code (specs/cli/code.md).

use std::borrow::Cow;
use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::ops::Range;

use grep_matcher::Matcher;
use grep_regex::{RegexMatcher, RegexMatcherBuilder};
use ignore::overrides::OverrideBuilder;
use lexopt::Arg::{Long, Short, Value};
use rayon::prelude::*;

use super::symbols::{Lines, one_line};
use super::tree::{Entry, Filter, Want, select};
use super::{Context, Io, engine, reason, text, unsupported};
use crate::index::manifest::BINARY;
use crate::index::{path_bytes, read_regular};
use crate::symbols::extract::Extractor;
use crate::symbols::languages::{self, LANGUAGES};
use crate::symbols::shape::{Code, Shape};

pub const HELP: &str = "\
Usage: code [OPTIONS] PATTERN... [PATH...]
Code of this shape, in the source files of the working directory or below PATH:
  PATH:LINE: SOURCE LINES
Several patterns are answered one after the other, each below its own line `pattern: PATTERN`.
White space, line breaks, and comments do not matter. A placeholder is in capital letters:
  $NAME        one part of the syntax: a name, a call, a block. The same name twice is the same code twice
  $_           one part, and each may differ
  $$$          any number of parts beside each other, also none; $$$NAME is the same with a name
Examples: 'kmalloc($SIZE, GFP_ATOMIC)'  'catch ($E) { }'  '$X.close()'  'if err != nil { return $$$ }'
The pattern must be a whole piece of code: with the bracket that closes, and not a half of a + b.
  -t LANGUAGE  as for symbols, such as java, or ts for .ts and .tsx without .js; can be repeated
  -g GLOB      only these files, as for rg
  -l           only the names of the files
Quote the pattern in a shell: $ and ( mean something there. A plain dollar sign before a capital letter is \\$.
Code inside of C macros is not found.
";

/// What is known of one file.
enum Seen {
    Nothing,
    Lines(Vec<u8>, usize),
    /// It has the words of the pattern, and cannot be parsed.
    LeftOut,
    Failed(String),
}

struct Search<'a> {
    shape: Shape,
    words: Vec<RegexMatcher>,
    /// None when the pattern is too long for one.
    order: Option<RegexMatcher>,
    languages: &'a [&'static str],
    names_only: bool,
    stop: &'a (dyn Fn() -> bool + Sync),
}

pub fn code(cx: &Context, args: Vec<OsString>, io: &mut Io) -> Result<i32, String> {
    let (mut languages, mut free, mut names_only) = (vec![], vec![], false);
    let mut globs = OverrideBuilder::new(&cx.cwd);
    let mut p = lexopt::Parser::from_args(args);
    let e = |e: lexopt::Error| e.to_string();
    while let Some(arg) = p.next().map_err(e)? {
        match arg {
            Short('t') | Long("type") => languages.push(languages::by_name(&text(p.value().map_err(e)?)?)?),
            Short('g') | Long("glob") => drop(globs.add(&text(p.value().map_err(e)?)?).map_err(|e| e.to_string())?),
            Short('l') | Long("files-with-matches") => names_only = true,
            Short('n') | Long("line-number") => {}
            Value(v) => free.push(v),
            other => return Err(unsupported(other)),
        }
    }
    if free.is_empty() {
        return Err("a pattern is required; see --help".into());
    }
    let mut patterns = vec![text(free.remove(0))?];
    let mut paths = vec![];
    for arg in free {
        if cx.cwd.join(&arg).exists() {
            paths.push(arg);
            continue;
        }
        let arg = text(arg)?;
        // A path with a mistake must not look like code that is nowhere.
        if arg.contains('/') && !arg.contains(|c: char| c.is_whitespace() || "$(){};=\"'".contains(c)) {
            return Err(format!("{arg}: No such file or directory"));
        }
        // A lone word is in far too many places.
        if arg.chars().all(|c| c.is_alphanumeric() || c == '_') {
            return Err(format!("{arg} is not a path, and as a pattern only a word: redvig refs {arg} finds the uses of a name"));
        }
        patterns.push(arg);
    }
    let filter = Filter { overrides: globs.build().map_err(|e| e.to_string())?, ..Default::default() };
    let asked = Asked { languages, names_only, paths, filter };
    if let [pattern] = &patterns[..] {
        return asked.find(cx, pattern, io);
    }
    let mut status = 1;
    for pattern in &patterns {
        if !io.out.write(format!("pattern: {pattern}\n").as_bytes()) {
            break;
        }
        // One pattern with a mistake does not take the answers of the others away.
        let one = asked.find(cx, pattern, io).unwrap_or_else(|e| {
            let _ = writeln!(io.err, "code: {pattern}: {e}");
            2
        });
        status = match (status, one) {
            (0, _) | (_, 0) => 0,
            (a, b) => a.max(b),
        };
    }
    Ok(status)
}

/// What is the same for each pattern of a call.
struct Asked {
    languages: Vec<&'static str>,
    names_only: bool,
    paths: Vec<OsString>,
    filter: Filter,
}

impl Asked {
    fn find(&self, cx: &Context, pattern: &str, io: &mut Io) -> Result<i32, String> {
        let shape = Shape::new(pattern)?;
        // A word of the pattern is a whole word, or part of a longer one such as `a.b` in a string.
        let pattern = |w: &String| engine::Pattern { patterns: vec![w.clone()], fixed: true, ..Default::default() };
        let patterns: Vec<_> = shape.words().iter().map(pattern).collect();
        let query = patterns.iter().map(|p| p.query()).fold(crate::index::trigram::Query::All, |a, b| a.and(b));
        let words = patterns.iter().map(|p| p.matcher(true)).collect::<Result<Vec<_>, _>>()?;
        let order = RegexMatcherBuilder::new().unicode(false).build(&shape.order()).ok();

        let mut failed = false;
        let err = &mut *io.err;
        let mut error = |path: &OsStr, e: std::io::Error| {
            failed = true;
            let _ = writeln!(err, "code: {}: {}", path.to_string_lossy(), reason(&e));
        };
        let mut entries = select(cx, &self.paths, &self.filter, &Want { query: &query, dirs: false, links: false, text: true }, &mut error);
        entries.retain(|e| languages::is_source(&path_bytes(&e.abs())));
        let cancel = io.out.cancel.clone();
        let stop = move || cancel.cancelled();
        let search = Search { shape, words, order, languages: &self.languages, names_only: self.names_only, stop: &stop };
        let (mut matches, mut left_out) = (0, 0);
        // A window at a time, so that a full output stops the work.
        'windows: for window in entries.chunks(rayon::current_num_threads() * 64) {
            let seen: Vec<Seen> = window.par_iter().map_init(Extractor::default, |x, e| search.file(x, e)).collect();
            if io.out.cancel.cancelled() {
                break;
            }
            for one in seen {
                match one {
                    Seen::Nothing => {}
                    Seen::LeftOut => left_out += 1,
                    Seen::Failed(e) => {
                        failed = true;
                        let _ = writeln!(io.err, "code: {e}");
                    }
                    Seen::Lines(lines, count) => {
                        matches += count;
                        if !io.out.write(&lines) {
                            break 'windows;
                        }
                    }
                }
            }
        }
        if left_out > 0 {
            let _ = writeln!(io.err, "code: {left_out} files with these words were not read as code (binary, over 2 MB, or too complicated): search them with rg");
        }
        if matches == 0 && !failed {
            let hint = match search.shape.open_bracket() {
                Some(b) => format!("the pattern has a {b} without its partner: write a whole piece of code, such as if ($X) {{ $$$ }}"),
                None => "a pattern must be a whole piece of code, such as a call or a statement; $X is one part, and $$$ any number".into(),
            };
            let _ = writeln!(io.err, "code: nothing has this shape; {hint}");
        }
        Ok(if failed { 2 } else { i32::from(matches == 0) })
    }
}

impl Search<'_> {
    fn file(&self, extractor: &mut Extractor, entry: &Entry) -> Seen {
        if (self.stop)() {
            return Seen::Nothing;
        }
        let content = match &entry.indexed {
            Some((index, i)) if index.manifest.flags(*i as usize) & BINARY == 0 => Cow::Borrowed(index.content(*i as usize)),
            // The index has a binary file only up to its first NUL byte.
            _ => match read_regular(&entry.abs()) {
                Ok(bytes) => Cow::Owned(bytes),
                Err(e) => return Seen::Failed(format!("{}: {}", String::from_utf8_lossy(&entry.display()), reason(&e))),
            },
        };
        if !self.words.iter().all(|w| w.is_match(&content).unwrap_or(true)) {
            return Seen::Nothing;
        }
        if entry.stale() {
            // Without the index this comes to an end: the entry has nothing to doubt.
            return if entry.abs().symlink_metadata().is_ok() { self.file(extractor, &entry.on_disk()) } else { Seen::Nothing };
        }
        let Some(language) = languages::of(&path_bytes(&entry.abs()), &content) else { return Seen::Nothing };
        if !self.languages.is_empty() && !self.languages.contains(&LANGUAGES[language].name) {
            return Seen::Nothing;
        }
        if self.order.as_ref().is_some_and(|o| !o.is_match(&content).unwrap_or(true)) {
            return Seen::Nothing;
        }
        let Some(tree) = extractor.tree(language, &content) else { return Seen::LeftOut };
        let found = self.shape.find(&Code::new(&tree, &content), self.stop);
        if found.is_empty() { Seen::Nothing } else { Seen::Lines(self.show(entry, &content, &found), found.len()) }
    }

    fn show(&self, entry: &Entry, text: &[u8], found: &[Range<usize>]) -> Vec<u8> {
        let (path, mut lines, mut out) = (entry.display(), Lines::new(text), vec![]);
        if self.names_only {
            return [&path[..], b"\n"].concat();
        }
        let mut last = 0..0;
        for range in found {
            // The whole lines around it. Two matches in the same lines are one answer.
            let start = text[..range.start].iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
            let end = text[range.end..].iter().position(|b| *b == b'\n').map_or(text.len(), |i| range.end + i);
            if last == (start..end) {
                continue;
            }
            last = start..end;
            out.extend_from_slice(&path);
            let _ = writeln!(out, ":{}: {}", lines.at(range.start), one_line(&text[start..end]));
        }
        out
    }
}
