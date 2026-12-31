//! `rg` and `grep`: two command lines for one engine.

use std::ffi::{OsStr, OsString};
use std::io::Read;

use globset::{Glob, GlobSet, GlobSetBuilder};
use grep_printer::{JSONBuilder, StandardBuilder, SummaryBuilder, SummaryKind};
use grep_searcher::SearcherBuilder;
use ignore::overrides::OverrideBuilder;
use ignore::types::TypesBuilder;
use lexopt::Arg::{Long, Short, Value};

use super::engine::{Pattern, Printer, Search};
use super::tree::{Filter, Want, select};
use super::{Context, Io, number, posix, reason, text, unsupported};
use crate::index::trigram::Query;

pub const RG_HELP: &str = "\
Usage: rg [OPTIONS] PATTERN [PATH...]
       rg [OPTIONS] --files [PATH...]
Rust regex syntax. Without PATH: the working directory; `-` is the standard input.
Skips ignored, hidden, and binary files, like ripgrep, and prints like
ripgrep into a pipe: no line numbers unless -n. Results are sorted by path.
Pattern:  -e PATTERN  -f FILE  -F fixed  -i ignore case  -s case sensitive
          -S smart case  -w word  -x whole line  -v invert
          -U multiline  --multiline-dotall  --crlf  --no-unicode
Output:   -n line numbers  -N none  -H/-I with/without file name  --column  -b
          -o only matches  -r REPLACEMENT  -A/-B/-C NUM context  --passthru
          -l files with matches  --files-without-match  -c count lines
          --count-matches  --include-zero  -m NUM per file  -q  --json
          --vimgrep  --heading  --trim  -M NUM  --max-columns-preview  -0
Files:    -g GLOB  --iglob GLOB  -t TYPE  -T TYPE  --type-add DEF  --type-list
          -d NUM max depth  -. hidden  --no-ignore  -u/-uu/-uuu  -a text
--include GLOB is -g GLOB, --exclude GLOB is -g !GLOB. Both can be repeated.
-g and -t narrow the search; they do not bring back ignored files.
.git is searched only with --no-ignore and --hidden together (-uu).
";

pub const GREP_HELP: &str = "\
Usage: grep [OPTIONS] PATTERN [FILE...]
       grep -r [OPTIONS] PATTERN [FILE_OR_DIRECTORY...]
Basic regular expressions; -E extended, -F fixed strings, -P Rust regex syntax
(Perl classes, but no look-around and no backreferences).
With -r, skips files that .gitignore leaves out, .git, and binary files;
--no-ignore searches all. Results are sorted by path.
Pattern:  -e PATTERN  -f FILE  -E  -F  -G  -P  -i  -w  -x  -v
Output:   -n  -H  -h  -o  -c  -l  -L  -q  -s  -m NUM  -A/-B/-C NUM  -NUM  -b  -Z
Files:    -r  --include GLOB  --exclude GLOB  --exclude-dir GLOB  -a  -I
          --no-ignore
";

/// The options of both commands.
#[derive(Default)]
struct Options {
    pattern: Pattern,
    invert: bool,
    text: bool,
    line_number: bool,
    with_filename: Option<bool>,
    heading: bool,
    column: bool,
    byte_offset: bool,
    only_matching: bool,
    per_match: bool,
    trim: bool,
    max_columns: Option<u64>,
    preview: bool,
    passthru: bool,
    replace: Option<String>,
    before: usize,
    after: usize,
    max_count: Option<u64>,
    summary: Option<SummaryKind>,
    include_zero: bool,
    json: bool,
    quiet: bool,
    null: bool,
    no_messages: bool,
    paths: Vec<OsString>,
}

fn builtin_paths(paths: &[OsString]) -> bool {
    paths.iter().any(|p| p == "-")
}

impl Options {
    /// Patterns, one per line, from `-f FILE`.
    fn patterns_from(&mut self, cx: &Context, file: OsString, io: &mut Io) -> Result<(), String> {
        let mut s = String::new();
        let read = if file == "-" {
            io.stdin.as_mut().ok_or("no standard input here")?.read_to_string(&mut s)
        } else {
            std::fs::File::open(cx.cwd.join(&file)).and_then(|mut f| f.read_to_string(&mut s))
        };
        read.map_err(|e| format!("{}: {}", file.to_string_lossy(), reason(&e)))?;
        self.pattern.patterns.extend(s.lines().map(String::from));
        Ok(())
    }

    fn run(mut self, name: &'static str, cx: &Context, filter: &Filter, io: &mut Io) -> Result<i32, String> {
        if self.max_count == Some(0) {
            return Ok(1);
        }
        let matcher = match self.pattern.matcher(self.text) {
            // `f(x` is no regex, so only the text can be meant, unless it has other signs of a regex.
            Err(e) if name == "rg" && self.pattern.bracket_in_text(&e) => {
                self.pattern.fixed = true;
                let _ = writeln!(io.err, "rg: this is no regex, so it was searched as plain text, as with -F");
                self.pattern.matcher(self.text)?
            }
            m => m?,
        };
        let mut asked = self.pattern.patterns.clone();
        let stdin = builtin_paths(&self.paths);
        if stdin && self.paths.len() > 1 {
            return Err("the standard input cannot be mixed with files".into());
        }
        let many = !stdin && (self.paths.len() != 1 || cx.cwd.join(&self.paths[0]).is_dir());
        let with_filename = self.with_filename.unwrap_or(many);
        if self.quiet {
            self.summary = Some(match self.summary {
                Some(SummaryKind::PathWithoutMatch) => SummaryKind::QuietWithoutMatch,
                _ => SummaryKind::QuietWithMatch,
            });
        }
        if self.only_matching && matches!(self.summary, Some(SummaryKind::Count)) && name == "rg" {
            self.summary = Some(SummaryKind::CountMatches);
        }
        // Counting matches of inverted lines means counting the lines.
        if self.invert && matches!(self.summary, Some(SummaryKind::CountMatches)) {
            self.summary = Some(SummaryKind::Count);
        }
        let null = self.null.then_some(0);
        let lines = self.summary.is_none() && !self.json;
        let printer = if let Some(kind) = self.summary {
            let mut b = SummaryBuilder::new();
            b.kind(kind).path(with_filename).path_terminator(null).exclude_zero(!self.include_zero);
            Printer::Summary(b)
        } else if self.json {
            Printer::Json(JSONBuilder::new())
        } else {
            let mut b = StandardBuilder::new();
            b.heading(self.heading)
                .path(with_filename)
                .path_terminator(null)
                .only_matching(self.only_matching)
                .per_match(self.per_match)
                .per_match_one_line(true)
                .replacement(self.replace.take().map(String::into_bytes))
                .max_columns(self.max_columns)
                .max_columns_preview(self.preview)
                .column(self.column)
                .byte_offset(self.byte_offset)
                .trim_ascii(self.trim);
            Printer::Lines(b)
        };
        let mut searcher = SearcherBuilder::new();
        searcher
            .invert_match(self.invert)
            .line_number(self.line_number || self.json)
            .multi_line(self.pattern.multiline)
            .max_matches(self.max_count);
        if lines || self.json {
            if self.passthru {
                searcher.passthru(true);
            } else {
                searcher.before_context(self.before).after_context(self.after);
            }
        }
        let context = lines && !self.passthru && self.before + self.after > 0;
        let between = match (lines && self.heading, context) {
            (true, _) => b"\n".to_vec(),
            (_, true) => b"--\n".to_vec(),
            _ => vec![],
        };
        // A file without a match counts in these.
        let all = self.invert
            || self.passthru
            || (self.include_zero && self.summary.is_some())
            || matches!(self.summary, Some(SummaryKind::PathWithoutMatch | SummaryKind::QuietWithoutMatch));
        let query = if all { Query::All } else { self.pattern.query() };
        let search = Search { matcher, searcher, printer, between, text: self.text, quiet: self.quiet, name };

        let (mut failed, mut no_path) = (false, false);
        let outcome = if stdin {
            let input = io.stdin.as_mut().ok_or("no standard input here")?;
            let label = if name == "rg" { "<stdin>" } else { "(standard input)" };
            search.run_reader(input, label, &mut io.out, io.err)
        } else {
            let quiet = self.no_messages;
            let err = &mut *io.err;
            let mut error = |path: &OsStr, e: std::io::Error| {
                failed = true;
                // A word that is no path was often meant as a second pattern.
                let word = path.to_string_lossy();
                if e.kind() == std::io::ErrorKind::NotFound && (!word.contains(['/', '\\', '.']) || word.contains([' ', '*', '(', '|', '"'])) {
                    no_path = true;
                    asked.push(word.into_owned());
                }
                if !quiet {
                    let _ = writeln!(err, "{name}: {}: {}", path.to_string_lossy(), reason(&e));
                }
            };
            let entries = select(cx, &self.paths, filter, &Want { query: &query, dirs: false, links: false, text: self.text }, &mut error);
            if no_path && !quiet {
                let all: Vec<String> = asked.iter().map(|p| format!("-e '{p}'")).collect();
                let _ = writeln!(io.err, "{name}: a word that is no option and no first pattern is a path; for lines with any of them: {name} {}", all.join(" "));
            }
            let mut none = std::io::sink();
            search.run(&entries, &mut io.out, if quiet { &mut none } else { &mut *io.err })
        };
        Ok(match (outcome.matched, failed || outcome.failed) {
            (true, true) if self.quiet => 0,
            (_, true) => 2,
            (true, false) => 0,
            (false, false) => 1,
        })
    }
}

fn no_color(value: OsString) -> Result<(), String> {
    match value.to_str() {
        Some("never" | "auto") => Ok(()),
        _ => Err("the output has no colors; use --color=never".into()),
    }
}

pub fn rg(cx: &Context, args: Vec<OsString>, io: &mut Io) -> Result<i32, String> {
    let mut o = Options::default();
    let mut f = Filter::default();
    let mut globs = OverrideBuilder::new(&cx.cwd);
    let mut types = TypesBuilder::new();
    types.add_defaults();
    let (mut files, mut type_list, mut unrestricted) = (false, false, 0);
    let (mut numbers, mut free, mut from_file) = (None, Vec::new(), false);
    let mut p = lexopt::Parser::from_args(args);
    let e = |e: lexopt::Error| e.to_string();
    while let Some(arg) = p.next().map_err(e)? {
        match arg {
            Short('e') | Long("regexp") => o.pattern.patterns.push(text(p.value().map_err(e)?)?),
            Short('f') | Long("file") => {
                from_file = true;
                o.patterns_from(cx, p.value().map_err(e)?, io)?;
            }
            Short('F') | Long("fixed-strings") => o.pattern.fixed = true,
            Short('i') | Long("ignore-case") => (o.pattern.ignore_case, o.pattern.smart_case) = (true, false),
            Short('s') | Long("case-sensitive") => (o.pattern.ignore_case, o.pattern.smart_case) = (false, false),
            Short('S') | Long("smart-case") => (o.pattern.ignore_case, o.pattern.smart_case) = (false, true),
            Short('w') | Long("word-regexp") => (o.pattern.word, o.pattern.line) = (true, false),
            Short('x') | Long("line-regexp") => (o.pattern.word, o.pattern.line) = (false, true),
            Short('v') | Long("invert-match") => o.invert = true,
            Short('U') | Long("multiline") => o.pattern.multiline = true,
            Long("multiline-dotall") => o.pattern.dotall = true,
            Long("crlf") => o.pattern.crlf = true,
            Long("no-unicode") => o.pattern.no_unicode = true,
            Short('n') | Long("line-number") => numbers = Some(true),
            Short('N') | Long("no-line-number") => numbers = Some(false),
            Short('H') | Long("with-filename") => o.with_filename = Some(true),
            Short('I') | Long("no-filename") => o.with_filename = Some(false),
            Long("heading") => o.heading = true,
            Long("no-heading") => o.heading = false,
            Long("column") => o.column = true,
            Long("no-column") => o.column = false,
            Short('b') | Long("byte-offset") => o.byte_offset = true,
            Short('o') | Long("only-matching") => o.only_matching = true,
            Short('r') | Long("replace") => o.replace = Some(text(p.value().map_err(e)?)?),
            Short('A') | Long("after-context") => o.after = number(p.value().map_err(e)?)?,
            Short('B') | Long("before-context") => o.before = number(p.value().map_err(e)?)?,
            Short('C') | Long("context") => {
                o.after = number(p.value().map_err(e)?)?;
                o.before = o.after;
            }
            Long("passthru" | "passthrough") => o.passthru = true,
            Short('l') | Long("files-with-matches") => o.summary = Some(SummaryKind::PathWithMatch),
            Long("files-without-match") => o.summary = Some(SummaryKind::PathWithoutMatch),
            Short('c') | Long("count") => o.summary = Some(SummaryKind::Count),
            Long("count-matches") => o.summary = Some(SummaryKind::CountMatches),
            Long("include-zero") => o.include_zero = true,
            Short('m') | Long("max-count") => o.max_count = Some(number(p.value().map_err(e)?)?),
            Short('q') | Long("quiet") => o.quiet = true,
            Long("json") => o.json = true,
            Long("vimgrep") => {
                (o.per_match, o.column, o.with_filename) = (true, true, Some(true));
                numbers = numbers.or(Some(true));
            }
            Long("trim") => o.trim = true,
            Short('M') | Long("max-columns") => o.max_columns = Some(number(p.value().map_err(e)?)?).filter(|n| *n > 0),
            Long("max-columns-preview") => o.preview = true,
            Short('0') | Long("null") => o.null = true,
            Short('a') | Long("text") => o.text = true,
            Short('g') | Long("glob") | Long("include") => {
                globs.add(&text(p.value().map_err(e)?)?).map_err(|e| e.to_string())?;
            }
            Long("exclude") => {
                let glob = text(p.value().map_err(e)?)?;
                globs.add(&format!("!{glob}")).map_err(|e| e.to_string())?;
            }
            Long("iglob") => {
                let glob = text(p.value().map_err(e)?)?;
                globs.case_insensitive(true).and_then(|g| g.add(&glob)).map_err(|e| e.to_string())?;
                globs.case_insensitive(false).map_err(|e| e.to_string())?;
            }
            Short('t') | Long("type") => {
                types.select(&text(p.value().map_err(e)?)?);
            }
            Short('T') | Long("type-not") => {
                types.negate(&text(p.value().map_err(e)?)?);
            }
            Long("type-add") => types.add_def(&text(p.value().map_err(e)?)?).map_err(|e| e.to_string())?,
            Long("type-list") => type_list = true,
            Long("files") => files = true,
            Short('d') | Long("max-depth" | "maxdepth") => f.max_depth = Some(number(p.value().map_err(e)?)?),
            Short('.') | Long("hidden") => f.hidden = true,
            Long("no-ignore") => f.no_ignore = true,
            Short('u') | Long("unrestricted") => unrestricted += 1,
            Long("no-messages") => o.no_messages = true,
            Long("color") => no_color(p.value().map_err(e)?)?,
            // Without influence on the result.
            Short('j') | Long("threads") => drop(p.value().map_err(e)?),
            Long("no-config" | "line-buffered" | "block-buffered" | "mmap" | "no-mmap") => {}
            Long("sort") => match p.value().map_err(e)?.to_str() {
                Some("path" | "none") => {}
                _ => return Err("results are always sorted by path".into()),
            },
            Short('P') | Long("pcre2") => return Err("PCRE2 is not supported: no look-around, no backreferences".into()),
            Value(v) => free.push(v),
            other => return Err(unsupported(other)),
        }
    }
    f.no_ignore |= unrestricted > 0;
    f.hidden |= unrestricted > 1;
    o.text |= unrestricted > 2;
    f.git_dir = f.no_ignore && f.hidden;
    f.overrides = globs.build().map_err(|e| e.to_string())?;
    f.types = types.build().map_err(|e| e.to_string())?;
    if type_list {
        for def in types.definitions() {
            io.out.line(format!("{}: {}", def.name(), def.globs().join(", ")).as_bytes());
        }
        return Ok(0);
    }
    if files {
        return list_files(cx, &free, &f, o.null, o.quiet, io);
    }
    if o.pattern.patterns.is_empty() && !from_file {
        if free.is_empty() {
            return Err("a pattern is required; see --help".into());
        }
        o.pattern.patterns.push(text(free.remove(0))?);
    }
    o.line_number = numbers.unwrap_or(o.column);
    o.paths = free;
    o.run("rg", cx, &f, io)
}

fn list_files(cx: &Context, paths: &[OsString], f: &Filter, null: bool, quiet: bool, io: &mut Io) -> Result<i32, String> {
    let mut failed = false;
    let err = &mut *io.err;
    let mut error = |path: &OsStr, e: std::io::Error| {
        failed = true;
        let _ = writeln!(err, "rg: {}: {}", path.to_string_lossy(), reason(&e));
    };
    let entries = select(cx, paths, f, &Want { query: &Query::All, dirs: false, links: false, text: false }, &mut error);
    if !quiet {
        for entry in &entries {
            let mut line = entry.display();
            line.push(if null { 0 } else { b'\n' });
            if !io.out.write(&line) {
                break;
            }
        }
    }
    Ok(if failed { 2 } else { i32::from(entries.is_empty()) })
}

#[derive(Clone, Copy, PartialEq)]
enum Syntax {
    Basic,
    Extended,
    Rust,
}

fn glob_set(globs: &[String]) -> Result<GlobSet, String> {
    let mut b = GlobSetBuilder::new();
    for g in globs {
        b.add(Glob::new(g.trim_end_matches('/')).map_err(|e| e.to_string())?);
    }
    b.build().map_err(|e| e.to_string())
}

pub fn grep(cx: &Context, args: Vec<OsString>, io: &mut Io) -> Result<i32, String> {
    let mut o = Options { include_zero: true, ..Default::default() };
    let mut f = Filter { hidden: true, ..Default::default() };
    let mut syntax = Syntax::Basic;
    let (mut recursive, mut from_file, mut free) = (false, false, Vec::new());
    let (mut include, mut exclude, mut exclude_dir) = (vec![], vec![], vec![]);
    // The number in `-5`, and the context options, which win over it.
    let mut digits = String::new();
    let (mut before, mut after) = (None, None);
    let mut p = lexopt::Parser::from_args(args);
    let e = |e: lexopt::Error| e.to_string();
    while let Some(arg) = p.next().map_err(e)? {
        match arg {
            Short('e') | Long("regexp") => o.pattern.patterns.push(text(p.value().map_err(e)?)?),
            Short('f') | Long("file") => {
                from_file = true;
                o.patterns_from(cx, p.value().map_err(e)?, io)?;
            }
            Short('G') | Long("basic-regexp") => (syntax, o.pattern.fixed) = (Syntax::Basic, false),
            Short('E') | Long("extended-regexp") => (syntax, o.pattern.fixed) = (Syntax::Extended, false),
            Short('P') | Long("perl-regexp") => (syntax, o.pattern.fixed) = (Syntax::Rust, false),
            Short('F') | Long("fixed-strings") => o.pattern.fixed = true,
            Short('i' | 'y') | Long("ignore-case") => o.pattern.ignore_case = true,
            Long("no-ignore-case") => o.pattern.ignore_case = false,
            Short('w') | Long("word-regexp") => o.pattern.word = true,
            Short('x') | Long("line-regexp") => o.pattern.line = true,
            Short('v') | Long("invert-match") => o.invert = true,
            Short('n') | Long("line-number") => o.line_number = true,
            Short('H') | Long("with-filename") => o.with_filename = Some(true),
            Short('h') | Long("no-filename") => o.with_filename = Some(false),
            Short('o') | Long("only-matching") => o.only_matching = true,
            Short('b') | Long("byte-offset") => o.byte_offset = true,
            Short('c') | Long("count") => o.summary = Some(SummaryKind::Count),
            Short('l') | Long("files-with-matches") => o.summary = Some(SummaryKind::PathWithMatch),
            Short('L') | Long("files-without-match") => o.summary = Some(SummaryKind::PathWithoutMatch),
            Short('q') | Long("quiet" | "silent") => o.quiet = true,
            Short('s') | Long("no-messages") => o.no_messages = true,
            Short('m') | Long("max-count") => o.max_count = Some(number(p.value().map_err(e)?)?),
            Short('A') | Long("after-context") => after = Some(number(p.value().map_err(e)?)?),
            Short('B') | Long("before-context") => before = Some(number(p.value().map_err(e)?)?),
            Short('C') | Long("context") => digits = text(p.value().map_err(e)?)?,
            Short(d @ '0'..='9') => digits.push(d),
            Short('Z') | Long("null") => o.null = true,
            Short('a') | Long("text") => o.text = true,
            // Binary files found by -r are left out anyway.
            Short('I') => {}
            Short('r' | 'R') | Long("recursive" | "dereference-recursive") => recursive = true,
            Long("include") => include.push(text(p.value().map_err(e)?)?),
            Long("exclude") => exclude.push(text(p.value().map_err(e)?)?),
            Long("exclude-dir") => exclude_dir.push(text(p.value().map_err(e)?)?),
            Long("no-ignore") => (f.no_ignore, f.git_dir) = (true, true),
            Long("color" | "colour") => {
                if let Some(v) = p.optional_value() {
                    no_color(v)?;
                }
            }
            Long("line-buffered") => {}
            Value(v) => free.push(v),
            other => return Err(unsupported(other)),
        }
    }
    if o.pattern.patterns.is_empty() && !from_file {
        if free.is_empty() {
            return Err("a pattern is required; see --help".into());
        }
        o.pattern.patterns.push(text(free.remove(0))?);
    }
    // A pattern with several lines is several patterns.
    let split = o.pattern.patterns.iter().flat_map(|p| p.split('\n'));
    let fixed = o.pattern.fixed;
    o.pattern.patterns = split
        .map(|p| if fixed || syntax == Syntax::Rust { p.into() } else { posix::to_rust(p, syntax == Syntax::Extended) })
        .collect();
    if o.pattern.line {
        o.pattern.word = false;
    }
    let context = if digits.is_empty() { 0 } else { number(digits.into())? };
    (o.before, o.after) = (before.unwrap_or(context), after.unwrap_or(context));
    (f.include, f.exclude, f.exclude_dir) = (glob_set(&include)?, glob_set(&exclude)?, glob_set(&exclude_dir)?);
    o.paths = free;
    // An MCP call has no standard input, so a grep that forgets -r can only mean the directory.
    recursive |= io.stdin.is_none() && (o.paths.is_empty() || o.paths.iter().any(|p| cx.cwd.join(p).is_dir()));
    let mut directories = false;
    if !recursive {
        if o.paths.is_empty() {
            o.paths.push("-".into());
        }
        let many = o.paths.len() > 1;
        let err = &mut *io.err;
        o.paths.retain(|p| {
            let dir = p != "-" && cx.cwd.join(p).is_dir();
            if dir {
                directories = true;
                if !o.no_messages {
                    let _ = writeln!(err, "grep: {}: Is a directory; use -r", p.to_string_lossy());
                }
            }
            !dir
        });
        if o.paths.is_empty() {
            return Ok(2);
        }
        o.with_filename = o.with_filename.or(Some(many));
    }
    let code = o.run("grep", cx, &f, io)?;
    Ok(if directories { 2 } else { code })
}
