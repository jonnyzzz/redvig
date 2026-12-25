//! `find`: the tests that do not change anything, over the files of the tree.

use std::ffi::OsString;
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use globset::{GlobBuilder, GlobMatcher};
use grep_matcher::Matcher;
use grep_regex::{RegexMatcher, RegexMatcherBuilder};

use super::tree::{Entry, Filter, Kind, Want, select};
use super::{Context, Io, posix, reason, text};
use crate::index::bytes_path;
use crate::index::trigram::Query;

pub const HELP: &str = "\
Usage: find [PATH...] [EXPRESSION]
Skips files that .gitignore leaves out, and .git; --no-ignore finds all.
Results are sorted by path. Links are not followed.
Tests:      -name GLOB  -iname GLOB  -path GLOB  -ipath GLOB  -regex RE  -iregex RE
            -type f|d|l  -size [+-]N[ckMG]  -empty  -mtime [+-]DAYS
            -mmin [+-]MINUTES  -newer FILE  -true  -false
Operators:  ( EXPR )  ! EXPR  -not EXPR  EXPR -a EXPR  EXPR -o EXPR
Actions:    -print  -print0  -prune  -quit
Options:    -maxdepth N  -mindepth N  -E or -regextype posix-extended  --no-ignore
There is no -exec and no -delete: this command only reads.
";

enum Expr {
    Const(bool),
    Name(GlobMatcher),
    Path(GlobMatcher),
    Regex(RegexMatcher),
    Type(Vec<char>),
    Size(Compare, u64),
    Empty,
    /// Age in units of so many seconds.
    Age(Compare, u64),
    Newer(SystemTime),
    Print(u8),
    Prune,
    Quit,
    Not(Box<Expr>),
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
}

/// `+N`, `-N`, or `N`.
struct Compare(std::cmp::Ordering, u64);

impl Compare {
    fn parse(s: &str) -> Result<Compare, String> {
        let (order, digits) = match s.as_bytes().first() {
            Some(b'+') => (std::cmp::Ordering::Greater, &s[1..]),
            Some(b'-') => (std::cmp::Ordering::Less, &s[1..]),
            _ => (std::cmp::Ordering::Equal, s),
        };
        digits.parse().map(|n| Compare(order, n)).map_err(|_| format!("not a valid number: {s}"))
    }
    fn test(&self, n: u64) -> bool {
        n.cmp(&self.1) == self.0
    }
}

struct Parser<'a> {
    cx: &'a Context<'a>,
    args: std::iter::Peekable<std::vec::IntoIter<String>>,
    filter: Filter,
    min_depth: usize,
    extended: bool,
    acts: bool,
}

impl Parser<'_> {
    fn or(&mut self) -> Result<Expr, String> {
        let mut left = self.and()?;
        while self.args.next_if(|a| a == "-o" || a == "-or").is_some() {
            left = Expr::Or(Box::new(left), Box::new(self.and()?));
        }
        Ok(left)
    }

    fn and(&mut self) -> Result<Expr, String> {
        let mut left = self.one()?;
        loop {
            let explicit = self.args.next_if(|a| a == "-a" || a == "-and").is_some();
            if !explicit && self.args.peek().is_none_or(|a| a == "-o" || a == "-or" || a == ")") {
                return Ok(left);
            }
            left = Expr::And(Box::new(left), Box::new(self.one()?));
        }
    }

    fn one(&mut self) -> Result<Expr, String> {
        let arg = self.args.next().ok_or("an expression is missing")?;
        let mut value = || self.args.next().ok_or(format!("{arg} needs a value"));
        Ok(match arg.as_str() {
            "(" => {
                let e = self.or()?;
                if self.args.next().as_deref() != Some(")") {
                    return Err("a ) is missing".into());
                }
                e
            }
            "!" | "-not" => Expr::Not(Box::new(self.one()?)),
            "-name" => Expr::Name(glob(&value()?, false)?),
            "-iname" => Expr::Name(glob(&value()?, true)?),
            "-path" | "-wholename" => Expr::Path(glob(&value()?, false)?),
            "-ipath" | "-iwholename" => Expr::Path(glob(&value()?, true)?),
            "-regex" | "-iregex" => {
                let pattern = posix::to_rust(&value()?, self.extended);
                let mut b = RegexMatcherBuilder::new();
                b.case_insensitive(arg == "-iregex");
                Expr::Regex(b.build(&format!("^(?:{pattern})$")).map_err(|e| e.to_string())?)
            }
            "-type" => {
                let kinds: Vec<char> = value()?.split(',').filter_map(|s| s.chars().next()).collect();
                if kinds.is_empty() || kinds.iter().any(|k| !"fdl".contains(*k)) {
                    return Err("-type supports f, d, and l".into());
                }
                Expr::Type(kinds)
            }
            "-size" => {
                let v = value()?;
                let (digits, unit) = match v.chars().last() {
                    Some('c') => (&v[..v.len() - 1], 1),
                    Some('k') => (&v[..v.len() - 1], 1 << 10),
                    Some('M') => (&v[..v.len() - 1], 1 << 20),
                    Some('G') => (&v[..v.len() - 1], 1 << 30),
                    _ => (&v[..], 512),
                };
                Expr::Size(Compare::parse(digits)?, unit)
            }
            "-empty" => Expr::Empty,
            "-mtime" => Expr::Age(Compare::parse(&value()?)?, 86400),
            "-mmin" => Expr::Age(Compare::parse(&value()?)?, 60),
            "-newer" => {
                let file = value()?;
                let time = fs::metadata(self.cx.cwd.join(&file)).and_then(|m| m.modified());
                Expr::Newer(time.map_err(|e| format!("{file}: {}", reason(&e)))?)
            }
            "-true" => Expr::Const(true),
            "-false" => Expr::Const(false),
            "-print" | "-print0" => {
                self.acts = true;
                Expr::Print(if arg == "-print" { b'\n' } else { 0 })
            }
            "-prune" => Expr::Prune,
            "-quit" => {
                self.acts = true;
                Expr::Quit
            }
            "-maxdepth" => {
                self.filter.max_depth = Some(value()?.parse().map_err(|_| "-maxdepth needs a number")?);
                Expr::Const(true)
            }
            "-mindepth" => {
                self.min_depth = value()?.parse().map_err(|_| "-mindepth needs a number")?;
                Expr::Const(true)
            }
            "-regextype" => {
                self.extended = matches!(value()?.as_str(), "posix-extended" | "egrep" | "posix-egrep");
                Expr::Const(true)
            }
            "--no-ignore" => {
                (self.filter.no_ignore, self.filter.git_dir) = (true, true);
                Expr::Const(true)
            }
            "-exec" | "-execdir" | "-ok" | "-okdir" | "-delete" | "-fprint" | "-fprint0" | "-fprintf" | "-fls" => {
                return Err(format!("{arg} is not supported: this command only reads"));
            }
            _ => return Err(format!("{arg} is not supported by redvig; see --help")),
        })
    }
}

/// `*` matches `/` too, as in `find -path`; names have none.
fn glob(pattern: &str, ignore_case: bool) -> Result<GlobMatcher, String> {
    // Braces are ordinary characters in a shell pattern.
    let escaped = pattern.replace('{', "[{]").replace('}', "[}]");
    let mut b = GlobBuilder::new(&escaped);
    b.literal_separator(false).case_insensitive(ignore_case).backslash_escape(true);
    b.build().map(|g| g.compile_matcher()).map_err(|e| e.to_string())
}

struct Visit<'a, 'b, 'c> {
    io: &'a mut Io<'b>,
    entry: &'c Entry,
    path: &'c [u8],
    now: u64,
    prune: bool,
    quit: bool,
}

impl Visit<'_, '_, '_> {
    fn name(&self) -> &[u8] {
        let trimmed = self.path.strip_suffix(b"/").unwrap_or(self.path);
        trimmed.rsplit(|b| *b == b'/').next().unwrap_or(trimmed)
    }

    fn test(&mut self, e: &Expr) -> bool {
        let meta = |entry: &Entry| fs::symlink_metadata(entry.abs()).ok();
        match e {
            Expr::Const(b) => *b,
            Expr::Name(g) => g.is_match(bytes_path(self.name())),
            Expr::Path(g) => g.is_match(bytes_path(self.path)),
            Expr::Regex(r) => r.is_match(self.path).unwrap_or(false),
            Expr::Type(kinds) => kinds.contains(&match self.entry.kind {
                Kind::File => 'f',
                Kind::Dir => 'd',
                Kind::Link => 'l',
                Kind::Special => '?',
            }),
            Expr::Size(c, unit) => meta(self.entry).is_some_and(|m| c.test(m.len().div_ceil(*unit))),
            Expr::Empty => match self.entry.kind {
                Kind::Dir => fs::read_dir(self.entry.abs()).is_ok_and(|mut d| d.next().is_none()),
                Kind::File => meta(self.entry).is_some_and(|m| m.len() == 0),
                Kind::Link | Kind::Special => false,
            },
            Expr::Age(c, unit) => meta(self.entry)
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .is_some_and(|t| c.test(self.now.saturating_sub(t.as_secs()) / unit)),
            Expr::Newer(than) => meta(self.entry).and_then(|m| m.modified().ok()).is_some_and(|t| t > *than),
            Expr::Print(end) => {
                self.quit |= !self.io.out.write(&[self.path, &[*end]].concat());
                true
            }
            Expr::Prune => {
                self.prune = true;
                true
            }
            Expr::Quit => {
                self.quit = true;
                true
            }
            Expr::Not(e) => !self.test(e),
            Expr::And(a, b) => self.test(a) && !self.quit && self.test(b),
            Expr::Or(a, b) => self.test(a) || (!self.quit && self.test(b)),
        }
    }
}

pub fn find(cx: &Context, args: Vec<OsString>, io: &mut Io) -> Result<i32, String> {
    let mut args = args.into_iter().map(text).collect::<Result<Vec<_>, _>>()?;
    let extended = args.first().is_some_and(|a| a == "-E");
    if extended {
        args.remove(0);
    }
    let expression = args.iter().position(|a| a.starts_with('-') || a == "(" || a == "!").unwrap_or(args.len());
    let rest = args.split_off(expression);
    let mut paths: Vec<OsString> = args.into_iter().map(Into::into).collect();
    if paths.is_empty() {
        paths.push(".".into());
    }
    let filter = Filter { hidden: true, ..Default::default() };
    let mut p = Parser { cx, args: rest.into_iter().peekable(), filter, min_depth: 0, extended, acts: false };
    let mut expr = if p.args.peek().is_some() { p.or()? } else { Expr::Const(true) };
    if let Some(extra) = p.args.next() {
        return Err(format!("unexpected {extra}"));
    }
    if !p.acts {
        expr = Expr::And(Box::new(expr), Box::new(Expr::Print(b'\n')));
    }

    let mut failed = false;
    let err = &mut *io.err;
    let mut error = |path: &std::ffi::OsStr, e: std::io::Error| {
        failed = true;
        let _ = writeln!(err, "find: {}: {}", path.to_string_lossy(), reason(&e));
    };
    let entries = select(cx, &paths, &p.filter, &Want { query: &Query::All, dirs: true, links: true, text: false }, &mut error);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let mut pruned: Option<(&Entry, Vec<u8>)> = None;
    for entry in &entries {
        if let Some((top, prefix)) = &pruned
            && std::sync::Arc::ptr_eq(&top.scope, &entry.scope)
            && entry.rel.starts_with(prefix)
        {
            continue;
        }
        let depth = if entry.rel.is_empty() { 0 } else { 1 + entry.rel.iter().filter(|b| **b == b'/').count() };
        if depth < p.min_depth {
            continue;
        }
        let path = entry.display();
        let mut visit = Visit { io: &mut *io, entry, path: &path, now, prune: false, quit: false };
        visit.test(&expr);
        if visit.quit {
            break;
        }
        if visit.prune && entry.kind == Kind::Dir {
            let prefix = if entry.rel.is_empty() { vec![] } else { [&entry.rel[..], b"/"].concat() };
            pruned = Some((entry, prefix));
        }
    }
    Ok(i32::from(failed))
}
