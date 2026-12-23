//! `ls`, `cat`, `head`, `tail`, `sed -n`, and `wc`: always from the disk.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::time::UNIX_EPOCH;

use grep_matcher::Matcher;
use grep_regex::{RegexMatcher, RegexMatcherBuilder};
use lexopt::Arg::{Long, Short, Value};

use super::{Context, Io, number, posix, reason, text, unsupported};
use crate::index::path_bytes;

pub const LS_HELP: &str = "\
Usage: ls [OPTIONS] [PATH...]
One name per line, all files on the disk, ignored ones too.
  -a, -A   hidden files too          -d  the directory itself
  -l       type, permissions, size, time (UTC), name
  -h       sizes with units          -p, -F  a / after directories
  -t       newest first              -S  largest first      -r  reverse
For a whole tree use find.
";
pub const CAT_HELP: &str = "Usage: cat [-n] [FILE...]\n  -n  number the lines\n";
pub const HEAD_HELP: &str = "\
Usage: head [-n LINES | -c BYTES] [FILE...]
  -n N, -N  the first N lines (10)    -n -N  all but the last N
  -c N      the first N bytes         -q     no file names
";
pub const TAIL_HELP: &str = "\
Usage: tail [-n LINES | -c BYTES] [FILE...]
  -n N, -N  the last N lines (10)     -n +N  from line N on
  -c N      the last N bytes          -q     no file names
";
pub const SED_HELP: &str = "\
Usage: sed -n [-E] SCRIPT [FILE...]
Only prints; it never edits. SCRIPT is commands separated by ; or newlines:
  [ADDRESS[,ADDRESS]][!]p    print    d  leave out    q  stop
ADDRESS is a line number, $ (the last line), or /REGEX/; the second may be +N.
  sed -n '100,150p' FILE     sed -n '/^fn main/,/^}/p' FILE
";
pub const WC_HELP: &str = "Usage: wc [-l] [-w] [-c] [-m] [FILE...]\n  -l lines  -w words  -c bytes  -m characters\n";

/// Calls `f` for each file, or the standard input, and reports what fails.
fn each(
    name: &str,
    cx: &Context,
    files: &[OsString],
    io: &mut Io,
    f: &mut dyn FnMut(&str, Input, &mut Io) -> io::Result<bool>,
) -> i32 {
    let default = [OsString::from("-")];
    let mut code = 0;
    for file in if files.is_empty() { &default[..] } else { files } {
        let label = file.to_string_lossy().into_owned();
        let input = if file == "-" {
            // Read here: the input is lent to one call only.
            let mut all = Vec::new();
            match io.stdin.as_mut() {
                Some(s) => s.read_to_end(&mut all).map(|_| Input::Memory(io::Cursor::new(all))),
                None => Err(io::Error::other("no standard input here; name a file")),
            }
        } else {
            File::open(cx.cwd.join(file)).and_then(|f| {
                if f.metadata()?.is_dir() { Err(io::ErrorKind::IsADirectory.into()) } else { Ok(Input::File(BufReader::with_capacity(1 << 16, f))) }
            })
        };
        match input.and_then(|i| f(&label, i, io)) {
            Ok(true) => {}
            Ok(false) => break,
            Err(e) => {
                code = 1;
                let _ = writeln!(io.err, "{name}: {label}: {}", reason(&e));
            }
        }
    }
    code
}

enum Input {
    File(BufReader<File>),
    Memory(io::Cursor<Vec<u8>>),
}

impl Input {
    fn reader(&mut self) -> &mut dyn BufRead {
        match self {
            Input::File(f) => f,
            Input::Memory(m) => m,
        }
    }
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        match self {
            Input::File(f) => f.seek(to),
            Input::Memory(m) => m.seek(to),
        }
    }
}

/// Copies up to `limit` bytes. Whether more output is wanted.
fn copy(from: &mut dyn BufRead, limit: u64, io: &mut Io) -> io::Result<bool> {
    let mut from = from.take(limit);
    loop {
        let part = from.fill_buf()?;
        if part.is_empty() {
            return Ok(true);
        }
        let len = part.len();
        if !io.out.write(part) {
            return Ok(false);
        }
        from.consume(len);
    }
}

pub fn cat(cx: &Context, args: Vec<OsString>, io: &mut Io) -> Result<i32, String> {
    let (mut numbered, mut files) = (false, Vec::new());
    let mut p = lexopt::Parser::from_args(args);
    while let Some(arg) = p.next().map_err(|e| e.to_string())? {
        match arg {
            Short('n') | Long("number") => numbered = true,
            Value(v) => files.push(v),
            other => return Err(unsupported(other)),
        }
    }
    let mut line_number = 0u64;
    Ok(each("cat", cx, &files, io, &mut |_, mut input, io| {
        if !numbered {
            return copy(input.reader(), u64::MAX, io);
        }
        let mut line = Vec::new();
        while input.reader().read_until(b'\n', &mut line)? > 0 {
            line_number += 1;
            if !io.out.write(format!("{line_number:>6}\t").as_bytes()) || !io.out.write(&line) {
                return Ok(false);
            }
            line.clear();
        }
        Ok(true)
    }))
}

/// What `head` and `tail` take.
enum Amount {
    Lines(u64),
    Bytes(u64),
    /// `head -n -N`, `tail -n +N`.
    OtherLines(u64),
}

/// The amount, the files, and whether to name them.
fn amount(args: Vec<OsString>, other: char) -> Result<(Amount, Vec<OsString>, bool), String> {
    let (mut amount, mut files, mut names, mut digits) = (Amount::Lines(10), Vec::new(), None, String::new());
    let mut p = lexopt::Parser::from_args(args);
    let e = |e: lexopt::Error| e.to_string();
    while let Some(arg) = p.next().map_err(e)? {
        match arg {
            Short('n') | Long("lines") => {
                let v = text(p.value().map_err(e)?)?;
                amount = match v.strip_prefix(other) {
                    Some(n) => Amount::OtherLines(number(n.into())?),
                    None => Amount::Lines(number(v.trim_start_matches(['+', '-']).into())?),
                };
            }
            Short('c') | Long("bytes") => amount = Amount::Bytes(number(p.value().map_err(e)?)?),
            Short(d @ '0'..='9') => {
                digits.push(d);
                amount = Amount::Lines(number(digits.clone().into())?);
            }
            Short('q') | Long("quiet" | "silent") => names = Some(false),
            Short('v') | Long("verbose") => names = Some(true),
            Value(v) => files.push(v),
            other => return Err(unsupported(other)),
        }
    }
    let names = names.unwrap_or(files.len() > 1);
    Ok((amount, files, names))
}

fn title(names: bool, first: &mut bool, label: &str, io: &mut Io) {
    if names {
        let gap = if std::mem::take(first) { "" } else { "\n" };
        io.out.write(format!("{gap}==> {label} <==\n").as_bytes());
    }
}

pub fn head(cx: &Context, args: Vec<OsString>, io: &mut Io) -> Result<i32, String> {
    let (amount, files, names) = amount(args, '-')?;
    let mut first = true;
    Ok(each("head", cx, &files, io, &mut |label, mut input, io| {
        title(names, &mut first, label, io);
        let from = input.reader();
        let (count, hold) = match amount {
            Amount::Bytes(n) => return copy(from, n, io),
            Amount::Lines(n) => (n, 0),
            Amount::OtherLines(n) => (u64::MAX, n as usize),
        };
        let mut held = std::collections::VecDeque::new();
        for _ in 0..count {
            let mut line = Vec::new();
            if from.read_until(b'\n', &mut line)? == 0 {
                break;
            }
            held.push_back(line);
            if held.len() > hold && !io.out.write(&held.pop_front().unwrap_or_default()) {
                return Ok(false);
            }
        }
        Ok(true)
    }))
}

pub fn tail(cx: &Context, args: Vec<OsString>, io: &mut Io) -> Result<i32, String> {
    let (amount, files, names) = amount(args, '+')?;
    let mut first = true;
    Ok(each("tail", cx, &files, io, &mut |label, mut input, io| {
        title(names, &mut first, label, io);
        match amount {
            Amount::OtherLines(n) => {
                let mut skipped = Vec::new();
                for _ in 1..n {
                    skipped.clear();
                    if input.reader().read_until(b'\n', &mut skipped)? == 0 {
                        break;
                    }
                }
            }
            Amount::Bytes(n) => {
                let size = input.seek(SeekFrom::End(0))?;
                input.seek(SeekFrom::Start(size.saturating_sub(n)))?;
            }
            Amount::Lines(n) => {
                let start = last_lines(&mut input, n)?;
                input.seek(SeekFrom::Start(start))?;
            }
        }
        copy(input.reader(), u64::MAX, io)
    }))
}

/// Where the last `n` lines start, read from the end.
fn last_lines(input: &mut Input, n: u64) -> io::Result<u64> {
    let size = input.seek(SeekFrom::End(0))?;
    if n == 0 {
        return Ok(size);
    }
    let (mut end, mut found) = (size, 0);
    let mut block = vec![0; 1 << 16];
    while end > 0 {
        let start = end.saturating_sub(block.len() as u64);
        let part = &mut block[..(end - start) as usize];
        input.seek(SeekFrom::Start(start))?;
        input.reader().read_exact(part)?;
        for (i, _) in part.iter().enumerate().rev().filter(|(_, b)| **b == b'\n') {
            let at = start + i as u64 + 1;
            // The newline that ends the file starts no line.
            if at < size {
                found += 1;
                if found == n {
                    return Ok(at);
                }
            }
        }
        end = start;
    }
    Ok(0)
}

pub fn wc(cx: &Context, args: Vec<OsString>, io: &mut Io) -> Result<i32, String> {
    let (mut show, mut files) = ([false; 4], Vec::new());
    let mut p = lexopt::Parser::from_args(args);
    while let Some(arg) = p.next().map_err(|e| e.to_string())? {
        match arg {
            Short('l') | Long("lines") => show[0] = true,
            Short('w') | Long("words") => show[1] = true,
            Short('m') | Long("chars") => show[2] = true,
            Short('c') | Long("bytes") => show[3] = true,
            Value(v) => files.push(v),
            other => return Err(unsupported(other)),
        }
    }
    if show == [false; 4] {
        show = [true, true, false, true];
    }
    let mut total = [0u64; 4];
    let row = |counts: &[u64; 4], label: &str| {
        let shown: Vec<String> = (0..4).filter(|i| show[*i]).map(|i| format!("{:>7}", counts[i])).collect();
        format!("{}{}{label}", shown.join(" "), if label.is_empty() { "" } else { " " })
    };
    let named = !files.is_empty();
    let code = each("wc", cx, &files, io, &mut |label, mut input, io| {
        let mut n = [0u64; 4];
        let mut in_word = false;
        loop {
            let part = input.reader().fill_buf()?;
            if part.is_empty() {
                break;
            }
            n[0] += part.iter().filter(|b| **b == b'\n').count() as u64;
            if show[1] {
                for b in part {
                    let space = b.is_ascii_whitespace() || *b == 0x0b;
                    n[1] += u64::from(!space && !in_word);
                    in_word = !space;
                }
            }
            // Every byte that does not continue a character starts one.
            n[2] += part.iter().filter(|b| **b & 0xc0 != 0x80).count() as u64;
            n[3] += part.len() as u64;
            let len = part.len();
            input.reader().consume(len);
        }
        total.iter_mut().zip(n).for_each(|(t, n)| *t += n);
        Ok(io.out.line(row(&n, if named { label } else { "" }).as_bytes()))
    });
    if files.len() > 1 {
        io.out.line(row(&total, "total").as_bytes());
    }
    Ok(code)
}

enum Address {
    Line(u64),
    Last,
    Regex(RegexMatcher),
    /// Lines after the start of the range.
    Plus(u64),
}

struct Command {
    from: Option<Address>,
    to: Option<Address>,
    not: bool,
    action: char,
    /// While inside a range: its first line.
    since: Option<u64>,
}

impl Address {
    /// Reads an address from the front of a script.
    fn parse(s: &mut &str, extended: bool, second: bool) -> Result<Option<Address>, String> {
        let digits = |s: &str| s.len() - s.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let parsed = match s.chars().next() {
            Some('$') => {
                *s = &s[1..];
                Address::Last
            }
            Some('+') if second => {
                let n = digits(&s[1..]);
                let line = s[1..1 + n].parse().map_err(|_| "a number must follow +")?;
                *s = &s[1 + n..];
                Address::Plus(line)
            }
            Some('0'..='9') => {
                let n = digits(s);
                let line = s[..n].parse().map_err(|_| "the line number is too large")?;
                *s = &s[n..];
                Address::Line(line)
            }
            Some('/') => {
                let (mut end, mut escaped) = (None, false);
                for (i, c) in s.char_indices().skip(1) {
                    if c == '/' && !escaped {
                        end = Some(i);
                        break;
                    }
                    escaped = c == '\\' && !escaped;
                }
                let end = end.ok_or("a / is missing")?;
                let pattern = posix::to_rust(&s[1..end].replace("\\/", "/"), extended);
                *s = &s[end + 1..];
                let ignore_case = s.starts_with('I');
                if ignore_case {
                    *s = &s[1..];
                }
                let mut b = RegexMatcherBuilder::new();
                b.case_insensitive(ignore_case);
                Address::Regex(b.build(&pattern).map_err(|e| e.to_string())?)
            }
            _ => return Ok(None),
        };
        Ok(Some(parsed))
    }

    fn matches(&self, n: u64, last: bool, line: &[u8]) -> bool {
        match self {
            Address::Line(l) => *l == n,
            Address::Last => last,
            Address::Regex(r) => r.is_match(line).unwrap_or(false),
            Address::Plus(_) => false,
        }
    }
}

impl Command {
    fn selects(&mut self, n: u64, last: bool, line: &[u8]) -> bool {
        let inside = match (&self.from, &self.to) {
            (None, _) => true,
            (Some(from), None) => from.matches(n, last, line),
            (Some(from), Some(to)) => {
                if let Some(since) = self.since {
                    let past = matches!(to, Address::Line(l) if n > *l);
                    let done = match to {
                        Address::Plus(p) => n >= since + p,
                        Address::Line(l) => n >= *l,
                        _ => to.matches(n, last, line),
                    };
                    if done {
                        self.since = None;
                    }
                    !past
                } else if from.matches(n, last, line) {
                    let single = match to {
                        Address::Line(l) => *l <= n,
                        Address::Plus(p) => *p == 0,
                        _ => false,
                    };
                    self.since = (!single).then_some(n);
                    true
                } else {
                    false
                }
            }
        };
        inside != self.not
    }
}

fn script(source: &str, extended: bool, out: &mut Vec<Command>) -> Result<(), String> {
    let mut s = source.trim_start_matches([' ', ';', '\n', '\t']);
    while !s.is_empty() {
        let from = Address::parse(&mut s, extended, false)?;
        s = s.trim_start();
        let mut to = None;
        if from.is_some() && s.starts_with(',') {
            s = s[1..].trim_start();
            to = Some(Address::parse(&mut s, extended, true)?.ok_or("an address must follow ,")?);
            s = s.trim_start();
        }
        let not = s.starts_with('!');
        s = s.trim_start_matches(['!', ' ']);
        let action = s.chars().next().unwrap_or(' ');
        if !"pdq".contains(action) {
            return Err(format!("only the commands p, d, and q are supported, not {s:?}; this command never edits"));
        }
        s = &s[1..];
        if !(s.is_empty() || s.starts_with([' ', ';', '\n', '\t'])) {
            return Err(format!("unexpected {s:?} after {action}"));
        }
        s = s.trim_start_matches([' ', ';', '\n', '\t']);
        out.push(Command { from, to, not, action, since: None });
    }
    Ok(())
}

pub fn sed(cx: &Context, args: Vec<OsString>, io: &mut Io) -> Result<i32, String> {
    let (mut silent, mut extended, mut sources, mut free) = (false, false, Vec::new(), Vec::new());
    let mut p = lexopt::Parser::from_args(args);
    while let Some(arg) = p.next().map_err(|e| e.to_string())? {
        match arg {
            Short('n') | Long("quiet" | "silent") => silent = true,
            Short('E' | 'r') | Long("regexp-extended") => extended = true,
            Short('e') | Long("expression") => sources.push(text(p.value().map_err(|e| e.to_string())?)?),
            Short('i') | Long("in-place") => return Err("this command never edits".into()),
            Value(v) => free.push(v),
            other => return Err(unsupported(other)),
        }
    }
    if sources.is_empty() {
        if free.is_empty() {
            return Err("a script is required; see --help".into());
        }
        sources.push(text(free.remove(0))?);
    }
    let mut commands = Vec::new();
    sources.iter().try_for_each(|s| script(s, extended, &mut commands))?;
    // After the last line of a `sed -n '1,50p'` nothing can follow.
    let end = commands
        .iter()
        .map(|c| match (&c.from, &c.to) {
            _ if c.not || !silent => None,
            (Some(Address::Line(l)), None) => Some(*l),
            (Some(Address::Line(a)), Some(Address::Line(b))) => Some(*a.max(b)),
            (Some(Address::Line(a)), Some(Address::Plus(p))) => Some(a + p),
            _ => None,
        })
        .reduce(|a, b| Some(a?.max(b?)))
        .flatten();
    let files = free.len().max(1);
    let (mut n, mut seen) = (0u64, 0);
    // A file may end without a newline; the next line still starts a new one.
    let mut open = false;
    let mut print = move |line: &[u8], io: &mut Io| {
        let gap = if open { &b"\n"[..] } else { b"" };
        open = !line.ends_with(b"\n");
        io.out.write(gap) && io.out.write(line)
    };
    Ok(each("sed", cx, &free, io, &mut |_, mut input, io| {
        seen += 1;
        let from = input.reader();
        let mut line = Vec::new();
        while from.read_until(b'\n', &mut line)? > 0 {
            n += 1;
            let last = seen == files && from.fill_buf()?.is_empty();
            let body = line.strip_suffix(b"\n").unwrap_or(&line);
            let (mut deleted, mut quit) = (false, false);
            for c in &mut commands {
                if c.selects(n, last, body) {
                    match c.action {
                        'p' => {
                            if !print(&line, io) {
                                return Ok(false);
                            }
                        }
                        'q' => quit = true,
                        _ => deleted = true,
                    }
                    if deleted || quit {
                        break;
                    }
                }
            }
            if !silent && !deleted && !print(&line, io) {
                return Ok(false);
            }
            if quit || end.is_some_and(|e| n >= e) {
                return Ok(false);
            }
            line.clear();
        }
        Ok(true)
    }))
}

#[derive(Default)]
struct Ls {
    all: bool,
    almost_all: bool,
    long: bool,
    human: bool,
    slash: bool,
    itself: bool,
    by_time: bool,
    by_size: bool,
    reverse: bool,
}

struct Listed {
    name: Vec<u8>,
    meta: fs::Metadata,
    target: Option<std::path::PathBuf>,
}

pub fn ls(cx: &Context, args: Vec<OsString>, io: &mut Io) -> Result<i32, String> {
    let (mut o, mut paths) = (Ls::default(), Vec::new());
    let mut p = lexopt::Parser::from_args(args);
    while let Some(arg) = p.next().map_err(|e| e.to_string())? {
        match arg {
            Short('a') | Long("all") => o.all = true,
            Short('A') | Long("almost-all") => o.almost_all = true,
            Short('l') => o.long = true,
            Short('h') | Long("human-readable") => o.human = true,
            Short('p' | 'F') | Long("classify") => o.slash = true,
            Short('d') | Long("directory") => o.itself = true,
            Short('t') => o.by_time = true,
            Short('S') => o.by_size = true,
            Short('r') | Long("reverse") => o.reverse = true,
            Short('1') => {}
            Short('R') | Long("recursive") => return Err("-R is not supported; use find".into()),
            Value(v) => paths.push(v),
            other => return Err(unsupported(other)),
        }
    }
    if paths.is_empty() {
        paths.push(".".into());
    }
    let mut code = 0;
    let (mut files, mut dirs) = (Vec::new(), Vec::new());
    for path in &paths {
        let abs = cx.cwd.join(path);
        // A link to a directory is listed as that directory, unless -l or -d.
        let read = fs::symlink_metadata(&abs).map(|m| (m, abs.is_dir()));
        match read {
            Ok((m, true)) if !o.itself && !(o.long && m.is_symlink()) => dirs.push((path, abs)),
            Ok((meta, _)) => {
                let target = fs::read_link(&abs).ok();
                files.push(Listed { name: path_bytes(path.as_ref()), meta, target });
            }
            Err(e) => {
                code = 2;
                let _ = writeln!(io.err, "ls: {}: {}", path.to_string_lossy(), reason(&e));
            }
        }
    }
    let mut first = files.is_empty();
    print(files, &o, io);
    for (path, abs) in dirs {
        if paths.len() > 1 {
            let gap = if first { "" } else { "\n" };
            io.out.write(format!("{gap}{}:\n", path.to_string_lossy()).as_bytes());
        }
        first = false;
        let list = match fs::read_dir(&abs) {
            Ok(list) => list,
            Err(e) => {
                code = 2;
                let _ = writeln!(io.err, "ls: {}: {}", path.to_string_lossy(), reason(&e));
                continue;
            }
        };
        let mut found = Vec::new();
        if o.all {
            for name in [".", ".."] {
                if let Ok(meta) = fs::metadata(abs.join(name)) {
                    found.push(Listed { name: name.into(), meta, target: None });
                }
            }
        }
        for entry in list.flatten() {
            let name = path_bytes(entry.file_name().as_ref());
            // An entry that is gone by now is not listed.
            if (o.all || o.almost_all || !name.starts_with(b"."))
                && let Ok(meta) = entry.metadata()
            {
                let target = if meta.is_symlink() { fs::read_link(entry.path()).ok() } else { None };
                found.push(Listed { name, meta, target });
            }
        }
        print(found, &o, io);
    }
    Ok(code)
}

fn print(mut list: Vec<Listed>, o: &Ls, io: &mut Io) {
    list.sort_by(|a, b| a.name.cmp(&b.name));
    if o.by_time {
        list.sort_by_key(|l| std::cmp::Reverse(l.meta.modified().ok()));
    } else if o.by_size {
        list.sort_by_key(|l| std::cmp::Reverse(l.meta.len()));
    }
    if o.reverse {
        list.reverse();
    }
    let sizes: Vec<String> = list.iter().map(|l| if o.human { human(l.meta.len()) } else { l.meta.len().to_string() }).collect();
    let width = sizes.iter().map(String::len).max().unwrap_or(0);
    for (l, size) in list.iter().zip(sizes) {
        let mut line = Vec::new();
        if o.long {
            line.extend(format!("{} {size:>width$} {} ", mode(&l.meta), time(&l.meta)).into_bytes());
        }
        line.extend(&l.name);
        if o.slash && l.meta.is_dir() && !l.name.ends_with(b"/") {
            line.push(b'/');
        }
        if let Some(target) = l.target.as_ref().filter(|_| o.long) {
            line.extend(b" -> ");
            line.extend(path_bytes(target));
        }
        if !io.out.line(&line) {
            return;
        }
    }
}

fn human(size: u64) -> String {
    let (mut n, mut unit) = (size as f64, "");
    for next in ["K", "M", "G", "T"] {
        if n < 1024.0 {
            break;
        }
        (n, unit) = (n / 1024.0, next);
    }
    if unit.is_empty() || n >= 10.0 { format!("{n:.0}{unit}") } else { format!("{n:.1}{unit}") }
}

fn mode(meta: &fs::Metadata) -> String {
    let kind = if meta.is_dir() {
        'd'
    } else if meta.is_symlink() {
        'l'
    } else {
        '-'
    };
    #[cfg(unix)]
    let bits = std::os::unix::fs::MetadataExt::mode(meta);
    #[cfg(not(unix))]
    let bits = if meta.permissions().readonly() { 0o444 } else { 0o644 };
    let rwx = (0..9).map(|i| if bits & (0o400 >> i) != 0 { ['r', 'w', 'x'][i % 3] } else { '-' });
    std::iter::once(kind).chain(rwx).collect()
}

/// The modification time as `2026-12-24 09:30`, UTC.
fn time(meta: &fs::Metadata) -> String {
    let secs = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64);
    let (days, rest) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    // Days to a civil date, in 400-year eras that start in March.
    let z = days + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (day, month) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year}-{month:02}-{day:02} {:02}:{:02}", rest / 3600, rest / 60 % 60)
}
