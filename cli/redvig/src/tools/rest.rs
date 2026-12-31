//! The lines that have a name and are neither a use nor a declaration of it for the syntax. `refs` shows them, so that
//! its answer has every line that `rg -w NAME` finds (specs/cli/symbols.md, § Every line).

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};

use grep_matcher::Matcher;
use rayon::prelude::*;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::symbols::{Lines, one_line};
use super::tree::{Entry, Filter, Want, select};
use super::{Context, Io, engine};
use crate::index::path_bytes;
use crate::index::read_regular;
use crate::symbols::extract::Extractor;
use crate::symbols::languages;

/// What is around the word, the most telling first.
pub const WHAT: [&str; 6] = ["macro", "code", "not parsed", "string", "comment", "text"];

/// With more lines than this, nothing is read as code: the answer has only their number.
pub const MAX_READ: usize = 300;

/// From here on, `WHAT` cannot be a use.
pub const NO_CODE: usize = 3;

/// The starts of the lines that are known, by the path from the root.
pub type Known = HashMap<Vec<u8>, HashSet<usize>>;

pub struct Rest {
    /// Of `WHAT`.
    pub what: usize,
    /// From the root.
    pub path: Vec<u8>,
    pub line: usize,
    pub text: String,
}

/// Whether these are too many to be read: then only their number is known.
pub fn unread(all: &[Rest]) -> bool {
    all.first().is_some_and(|r| r.line == 0)
}

/// The start of the line around an offset.
pub fn line_start(text: &[u8], offset: usize) -> usize {
    text[..offset.min(text.len())].iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1)
}

/// `None` when a file could not be read or the search was stopped: then nobody can say that these are all.
pub fn rest(cx: &Context, io: &Io, root: &std::path::Path, paths: &[OsString], name: &str, known: &Known) -> Option<Vec<Rest>> {
    let pattern = engine::Pattern { patterns: vec![name.into()], fixed: true, word: true, ..Default::default() };
    let (query, matcher) = (pattern.query(), pattern.matcher(true).ok()?);
    let mut failed = false;
    let mut error = |_: &OsStr, _: std::io::Error| failed = true;
    let whole = [root.as_os_str().to_owned()];
    let paths = if paths.is_empty() { &whole } else { paths };
    let entries = select(cx, paths, &Filter::default(), &Want { query: &query, dirs: false, links: false, text: false }, &mut error);
    if failed {
        return None;
    }
    let cancel = io.out.cancel.clone();
    let count = AtomicUsize::new(0);
    let one = |extractor: &mut Extractor, entry: &Entry| -> Option<Vec<Rest>> {
        if cancel.cancelled() {
            return None;
        }
        let abs = entry.abs();
        let mut content = match &entry.indexed {
            Some((index, i)) => Cow::Borrowed(index.content(*i as usize)),
            None => Cow::Owned(read_regular(&abs).ok()?),
        };
        // Most candidates do not have the word: nothing else may come before this.
        if !matcher.is_match(&content).ok()? {
            return Some(Vec::new());
        }
        if entry.stale() {
            content = match read_regular(&abs) {
                Ok(bytes) => Cow::Owned(bytes),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(Vec::new()),
                Err(_) => return None,
            };
        }
        // As rg: a binary file ends at its first NUL byte.
        let content = &content[..content.iter().position(|b| *b == 0).unwrap_or(content.len())];
        let path = path_bytes(abs.strip_prefix(root).ok()?);
        let known = known.get(&path);
        let (mut found, mut last) = (Vec::new(), None);
        matcher
            .find_iter(content, |m| {
                let start = line_start(content, m.start());
                if last != Some(start) && !known.is_some_and(|k| k.contains(&start)) {
                    found.push(m.start());
                }
                last = Some(start);
                true
            })
            .ok()?;
        if found.is_empty() {
            return Some(Vec::new());
        }
        if count.fetch_add(found.len(), Ordering::Relaxed) + found.len() > MAX_READ {
            let line = |_| Rest { what: 1, path: path.clone(), line: 0, text: String::new() };
            return Some(found.into_iter().map(line).collect());
        }
        let language = languages::is_source(&path).then(|| languages::of(&path, content)).flatten();
        let tree = language.and_then(|l| extractor.tree(l, content));
        let mut lines = Lines::new(content);
        let line = |at: usize| {
            let start = line_start(content, at);
            let end = content[at..].iter().position(|b| *b == b'\n').map_or(content.len(), |i| at + i);
            let what = match (&tree, language) {
                (Some(tree), _) => around(tree.root_node().descendant_for_byte_range(at, at + name.len())),
                (None, Some(_)) => 2,
                (None, None) => 5,
            };
            Rest { what, path: path.clone(), line: lines.at(at), text: one_line(&content[start..end]) }
        };
        Some(found.into_iter().map(line).collect())
    };
    let found: Option<Vec<Vec<Rest>>> = entries.par_iter().map_init(Extractor::default, one).collect();
    let mut found: Vec<Rest> = found?.into_iter().flatten().collect();
    // Either all of them were read, or none counts as read: a filter can leave few of many.
    if found.len() > MAX_READ {
        found.iter_mut().for_each(|r| r.line = 0);
    }
    // The files are in the order of their paths already.
    found.sort_by_key(|r| r.what);
    Some(found)
}

fn around(mut node: Option<tree_sitter::Node>) -> usize {
    while let Some(n) = node {
        let kind = n.kind();
        if kind.contains("comment") {
            return 4;
        }
        if kind.starts_with("preproc") && (kind.contains("def") || kind.contains("arg")) {
            return 0;
        }
        if kind.contains("interpolation") || kind.contains("substitution") {
            return 1;
        }
        if kind.contains("string") || kind.contains("char_literal") {
            return 3;
        }
        if n.is_error() {
            return 2;
        }
        node = n.parent();
    }
    1
}

/// Whether a path is a test by the usual names of directories and files.
pub fn is_test(path: &[u8]) -> bool {
    let path = String::from_utf8_lossy(path);
    let mut names: Vec<&str> = path.split('/').collect();
    let file = names.pop().unwrap_or_default();
    let dir = |d: &&str| {
        let d = d.to_ascii_lowercase();
        let words = ["test", "tests", "testsuite", "testing", "testdata", "testsrc", "testfixtures", "androidtest", "selftests", "spec", "__tests__", "__mocks__"];
        words.contains(&d.as_str()) || ["-test", "-tests", "_test", "_tests", ".test", ".tests", "-testsuite"].iter().any(|e| d.ends_with(e))
    };
    let stem = file.split('.').next().unwrap_or_default();
    let camel = ["Test", "Tests", "TestCase", "IT", "Spec"].iter().any(|e| {
        stem.strip_suffix(e).is_some_and(|s| s.ends_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit()))
    });
    names.iter().any(dir)
        || camel
        || stem.starts_with("test_")
        || ["_test", "_tests"].iter().any(|e| stem.ends_with(e))
        || stem == "conftest"
        || [".test.", ".spec."].iter().any(|e| file.contains(e))
}

#[cfg(test)]
mod tests {
    use super::is_test;

    #[test]
    fn tests_by_their_paths() {
        for yes in [
            "server/src/test/java/A.java", "pkg/kubelet/kubelet_test.go", "js/src/a.test.ts", "js/src/a.spec.tsx", "tools/testing/selftests/x.c",
            "platform/platform-tests/testSrc/a.kt", "a/UserProviderTest.java", "a/UserIT.java", "test_shop.py", "a/conftest.py",
        ] {
            assert!(is_test(yes.as_bytes()), "{yes}");
        }
        for no in ["src/main/java/Contest.java", "src/latest/a.go", "kernel/attest.c", "src/AUDIT.java", "a/Tester.java", "protest/a.py", "lib/test.h.in.md/x"] {
            assert!(!is_test(no.as_bytes()), "{no}");
        }
    }
}
