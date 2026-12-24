//! From a regex to the trigrams that every match must contain.
//!
//! The index stores the ASCII-lowercased trigrams of each chunk. A [`Query`]
//! is a necessary condition: a chunk that fails it has no match, a chunk that
//! passes is searched with the real regex. So it may be too weak, never too
//! strong. The method is Russ Cox's, "Regular Expression Matching with a
//! Trigram Index".

use regex_syntax::hir::{Class, Hir, HirKind};

/// The most strings tracked for one subexpression.
const MAX_SET: usize = 64;
/// The longest string tracked before it is cut into trigrams.
const MAX_LEN: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Query {
    /// No condition: every chunk is a candidate.
    All,
    Tri(u32),
    And(Vec<Query>),
    Or(Vec<Query>),
}

impl Query {
    pub fn and(self, other: Query) -> Query {
        match (self, other) {
            (Query::All, q) | (q, Query::All) => q,
            (Query::And(mut a), Query::And(b)) => {
                b.into_iter().for_each(|q| push(&mut a, q));
                Query::And(a)
            }
            (Query::And(mut a), q) | (q, Query::And(mut a)) => {
                push(&mut a, q);
                Query::And(a)
            }
            (a, b) if a == b => a,
            (a, b) => Query::And(vec![a, b]),
        }
    }

    pub fn or(self, other: Query) -> Query {
        match (self, other) {
            (Query::All, _) | (_, Query::All) => Query::All,
            (Query::Or(mut a), Query::Or(b)) => {
                b.into_iter().for_each(|q| push(&mut a, q));
                Query::Or(a)
            }
            (Query::Or(mut a), q) | (q, Query::Or(mut a)) => {
                push(&mut a, q);
                Query::Or(a)
            }
            (a, b) if a == b => a,
            (a, b) => Query::Or(vec![a, b]),
        }
    }
}

fn push(list: &mut Vec<Query>, q: Query) {
    if !list.contains(&q) {
        list.push(q);
    }
}

/// The trigram of three bytes, ASCII-lowercased. `None` when it spans lines:
/// the index leaves those out.
pub fn trigram(b: &[u8]) -> Option<u32> {
    let [x, y, z] = [b[0], b[1], b[2]].map(|c| c.to_ascii_lowercase());
    (x != b'\n' && y != b'\n' && z != b'\n').then(|| u32::from(x) << 16 | u32::from(y) << 8 | u32::from(z))
}

type Set = Vec<Vec<u8>>;

/// What is known about the matches of a subexpression.
struct Info {
    /// All matches, when they are few.
    exact: Option<Set>,
    /// Every match starts with one of these, and ends with one of those.
    prefix: Set,
    suffix: Set,
    query: Query,
}

/// The query for a parsed regex.
pub fn query(hir: &Hir) -> Query {
    info(hir).inexact().query
}

fn nothing_known() -> Info {
    Info { exact: None, prefix: vec![vec![]], suffix: vec![vec![]], query: Query::All }
}

fn exact(set: Set) -> Info {
    Info { exact: Some(set), prefix: vec![], suffix: vec![], query: Query::All }
}

fn of_strings(set: &Set) -> Query {
    let mut all: Option<Query> = None;
    for s in set {
        let one = s.windows(3).filter_map(trigram).fold(Query::All, |q, t| q.and(Query::Tri(t)));
        all = Some(match all {
            None => one,
            Some(q) => q.or(one),
        });
    }
    all.unwrap_or(Query::All)
}

impl Info {
    fn inexact(self) -> Info {
        let Some(set) = self.exact else { return self };
        let query = of_strings(&set);
        Info { exact: None, prefix: set.clone(), suffix: set, query }
    }
}

fn info(hir: &Hir) -> Info {
    match hir.kind() {
        HirKind::Empty | HirKind::Look(_) => exact(vec![vec![]]),
        HirKind::Literal(lit) => exact(vec![lit.0.to_ascii_lowercase()]),
        HirKind::Class(class) => match class_strings(class) {
            Some(set) => exact(set),
            None => nothing_known(),
        },
        HirKind::Capture(c) => info(&c.sub),
        HirKind::Concat(parts) => parts.iter().map(info).reduce(concat).unwrap_or_else(|| exact(vec![vec![]])),
        HirKind::Alternation(parts) => parts.iter().map(info).reduce(alternate).unwrap_or_else(nothing_known),
        HirKind::Repetition(r) => match (r.min, r.max) {
            (1, Some(1)) => info(&r.sub),
            (0, Some(1)) => alternate(info(&r.sub), exact(vec![vec![]])),
            (0, _) => nothing_known(),
            (min, max) => {
                // The mandatory copies, a few of them; more may follow.
                let copies = min.min(4);
                let all = (0..copies).map(|_| info(&r.sub)).reduce(concat).unwrap_or_else(nothing_known);
                if max == Some(copies) { all } else { concat(all, nothing_known()) }
            }
        },
    }
}

fn class_strings(class: &Class) -> Option<Set> {
    let mut set = Set::new();
    match class {
        Class::Unicode(c) => {
            if c.ranges().iter().map(|r| r.len()).sum::<usize>() > MAX_SET {
                return None;
            }
            for ch in c.ranges().iter().flat_map(|r| r.start()..=r.end()) {
                set.push(ch.to_ascii_lowercase().to_string().into_bytes());
            }
        }
        Class::Bytes(c) => {
            if c.ranges().iter().map(|r| r.len()).sum::<usize>() > MAX_SET {
                return None;
            }
            for b in c.ranges().iter().flat_map(|r| r.start()..=r.end()) {
                set.push(vec![b.to_ascii_lowercase()]);
            }
        }
    }
    dedup(&mut set);
    Some(set)
}

fn dedup(set: &mut Set) {
    set.sort_unstable();
    set.dedup();
}

/// `a` followed by `b`, or `None` when that is too much to track.
fn cross(a: &Set, b: &Set) -> Option<Set> {
    if a.len() * b.len() > MAX_SET {
        return None;
    }
    let mut set: Set = a.iter().flat_map(|x| b.iter().map(move |y| [&x[..], y].concat())).collect();
    dedup(&mut set);
    set.iter().all(|s| s.len() <= MAX_LEN).then_some(set)
}

fn concat(a: Info, b: Info) -> Info {
    if let (Some(x), Some(y)) = (&a.exact, &b.exact)
        && let Some(set) = cross(x, y)
    {
        return exact(set);
    }
    let (a_exact, b_exact) = (a.exact.clone(), b.exact.clone());
    let (a, b) = (a.inexact(), b.inexact());
    // The trigrams that span the border.
    let border = match cross(&last_two(&a.suffix), &first_two(&b.prefix)) {
        Some(set) => of_strings(&set),
        None => Query::All,
    };
    let prefix = a_exact.and_then(|x| cross(&x, &b.prefix)).unwrap_or(a.prefix);
    let suffix = b_exact.and_then(|y| cross(&a.suffix, &y)).unwrap_or(b.suffix);
    Info { exact: None, prefix, suffix, query: a.query.and(b.query).and(border) }
}

fn first_two(set: &Set) -> Set {
    let mut out: Set = set.iter().map(|s| s[..s.len().min(2)].to_vec()).collect();
    dedup(&mut out);
    out
}

fn last_two(set: &Set) -> Set {
    let mut out: Set = set.iter().map(|s| s[s.len().saturating_sub(2)..].to_vec()).collect();
    dedup(&mut out);
    out
}

fn union(mut a: Set, b: Set) -> Option<Set> {
    a.extend(b);
    dedup(&mut a);
    (a.len() <= MAX_SET).then_some(a)
}

fn alternate(a: Info, b: Info) -> Info {
    if let (Some(x), Some(y)) = (&a.exact, &b.exact)
        && let Some(set) = union(x.clone(), y.clone())
    {
        return exact(set);
    }
    let (a, b) = (a.inexact(), b.inexact());
    Info {
        exact: None,
        prefix: union(a.prefix, b.prefix).unwrap_or_else(|| vec![vec![]]),
        suffix: union(a.suffix, b.suffix).unwrap_or_else(|| vec![vec![]]),
        query: a.query.or(b.query),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(pattern: &str) -> Query {
        query(&regex_syntax::ParserBuilder::new().utf8(false).build().parse(pattern).unwrap())
    }

    /// Whether a text with these contents would be a candidate.
    fn candidate(q: &Query, text: &str) -> bool {
        let has = |t: u32| text.as_bytes().windows(3).any(|w| trigram(w) == Some(t));
        match q {
            Query::All => true,
            Query::Tri(t) => has(*t),
            Query::And(l) => l.iter().all(|q| candidate(q, text)),
            Query::Or(l) => l.iter().any(|q| candidate(q, text)),
        }
    }

    #[test]
    fn a_match_is_always_a_candidate() {
        let cases = [
            ("foobar", "xx FooBar foobar"),
            ("foo.*bar", "foo and bar"),
            ("foo(bar|baz)+qux", "foobarbazqux"),
            ("(?i)kernel", "\u{212A}ernel"),
            ("(?i)KERNEL", "kernel"),
            ("(?i)straße", "STRAßE"),
            ("[a-f]oo[0-9]", "coo7"),
            ("ab?c", "ac"),
            ("ab?cd", "acd"),
            ("(abc){2,}", "abcabcabc"),
            ("(ab){3}c", "abababc"),
            ("x{5}", "xxxxx"),
            ("(ab){6}z", "ababababababz"),
            ("^foo$", "foo"),
            (r"\bfn\s+main\b", "fn   main"),
            ("a|bcd", "a"),
            ("abc\ndef", "abc\ndef"),
            ("(foo|b)ar", "bar"),
            ("(|foo)bar", "bar"),
            (".{3}abc", "123abc"),
            ("тест", "это тест"),
            ("(?i)тест", "ТЕСТ"),
        ];
        for (pattern, text) in cases {
            assert!(candidate(&q(pattern), text), "{pattern} on {text}: {:?}", q(pattern));
        }
    }

    #[test]
    fn literals_filter() {
        for (pattern, text) in [
            ("foobar", "foo bar"),
            ("foo.*bar", "foo baz"),
            ("foo(bar|baz)", "foobaq"),
            ("(?i)EXPORT_SYMBOL", "export symbol"),
            (r"\w+_init\(", "init()"),
            ("[ab]cde", "xcde"),
            ("(abc)+d", "abd"),
        ] {
            assert!(!candidate(&q(pattern), text), "{pattern} on {text}: {:?}", q(pattern));
        }
        assert_eq!(q("ab"), Query::All);
        assert_eq!(q(".*"), Query::All);
    }
}
