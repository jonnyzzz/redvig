//! `search` (specs/cli/describe.md): code by what it does, in words.

use std::ffi::OsString;
use std::io::Write;

use lexopt::Arg::{Long, Short, Value};

use super::symbols::{Answer, Files, Lines, Repository, value};
use super::{Context, Io, number, text, unsupported};
use crate::describe;

pub const HELP: &str = "\
Usage: search [OPTIONS] \"DESCRIPTION\" [PATH...]
The places in the source code of the Git repository, or below PATH, that fit a description best, the best one first:
  PATH:FIRST-LAST and the lines
  -n N         show N places instead of 5, at most 50
  -l           only PATH:FIRST-LAST, without the lines
  -p PACKAGE   in this package or below it, by any name that package takes
  -t LANGUAGE  as for rg, such as java, or ts for .ts and .tsx without .js
Write the DESCRIPTION in English, whatever language the comments have: other languages are not understood.
Say what the code does, with the words that it would use: \"remove expired user sessions\".
This is a choice of places, never all of them. For all uses of a name take refs, for all lines with a text rg.
";

pub fn search(cx: &Context, args: Vec<OsString>, io: &mut Io) -> Result<i32, String> {
    let mut parser = lexopt::Parser::from_args(args);
    let (mut query, mut paths, mut files, mut most, mut list) = (None, Vec::new(), Files::default(), 5usize, false);
    while let Some(a) = parser.next().map_err(|e| e.to_string())? {
        match a {
            Short('n') => most = number(value(&mut parser)?)?,
            Short('l') => list = true,
            Short('p') | Long("package") => files.set_package(value(&mut parser)?)?,
            Short('t') | Long("type") => files.set_language(value(&mut parser)?)?,
            Value(v) if query.is_none() => query = Some(text(v)?),
            Value(v) => paths.push(v),
            other => return Err(unsupported(other)),
        }
    }
    let query = query.ok_or("a DESCRIPTION is missing")?;
    if !(1..=50).contains(&most) {
        return Err("-n takes a number from 1 to 50".into());
    }
    // The model has English words only: others would give places by chance.
    if query.chars().any(|c| c.is_alphabetic() && !c.is_ascii()) {
        return Err("write the DESCRIPTION in English: other languages are not understood".into());
    }
    let repo = Repository::around(cx, &cx.cwd);
    files.paths = paths.iter().map(|p| repo.relative(cx, p)).collect::<Answer<_>>()?;
    let cancel = io.out.cancel.clone();
    let stop = move || cancel.cancelled();
    let (symbols, hits) = repo.ask(cx, io, |symbols| describe::find(symbols, &query, most, |p, f| files.keep(symbols, p, f), &stop))?;
    let hits = hits.map_err(|e| e.to_string())?;
    if hits.is_empty() {
        let _ = writeln!(io.err, "search: nothing fits. It looks at source files only; try other words, or rg for an exact text");
        return Ok(1);
    }
    for (n, hit) in hits.iter().enumerate() {
        let part = &symbols.parts[hit.part];
        let (path, all) = (repo.show(&part.path(hit.file)), part.text(hit.file));
        let end = hit.end.min(all.len());
        let mut out = Vec::new();
        if n > 0 && !list {
            out.push(b'\n');
        }
        out.extend_from_slice(&path);
        let _ = writeln!(out, ":{}", Lines::new(all).range(all, (hit.start, end)));
        if !list {
            // A line of a generated file can be very long.
            let shown = String::from_utf8_lossy(all.get(hit.start..end).unwrap_or_default());
            let shown = shown.trim_end();
            out.extend_from_slice(shown.get(..shown.floor_char_boundary(1500)).unwrap_or_default().as_bytes());
            out.push(b'\n');
        }
        if !io.out.write(&out) {
            break;
        }
    }
    Ok(0)
}
