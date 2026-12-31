//! The search itself, for `rg` and `grep`: ripgrep's matcher, searcher, and
//! printer over the selected entries, in parallel, printed in order.

use std::io;

use grep_printer::{JSONBuilder, StandardBuilder, Stats, SummaryBuilder};
use grep_regex::{RegexMatcher, RegexMatcherBuilder};
use grep_searcher::{BinaryDetection, Searcher, SearcherBuilder};
use rayon::prelude::*;

use super::Out;
use super::tree::Entry;
use crate::index::{bytes_path, open_regular};
use crate::index::manifest::BINARY;
use crate::index::trigram::{self, Query};

pub enum Printer {
    Lines(StandardBuilder),
    Summary(SummaryBuilder),
    Json(JSONBuilder),
}

pub struct Search {
    pub matcher: RegexMatcher,
    pub searcher: SearcherBuilder,
    pub printer: Printer,
    /// Printed between the results of two files.
    pub between: Vec<u8>,
    /// Search binary files as if they were text.
    pub text: bool,
    /// Only the exit code matters.
    pub quiet: bool,
    /// How errors name the command.
    pub name: &'static str,
}

/// The regex options that `rg` and `grep` share.
#[derive(Default, Clone)]
pub struct Pattern {
    pub patterns: Vec<String>,
    pub fixed: bool,
    pub ignore_case: bool,
    pub smart_case: bool,
    pub word: bool,
    pub line: bool,
    pub multiline: bool,
    pub dotall: bool,
    pub no_unicode: bool,
    pub crlf: bool,
}

impl Pattern {
    /// Whether the error is about a bracket without its partner, in a text without other signs of a regex.
    pub fn bracket_in_text(&self, error: &str) -> bool {
        let text = |p: &String| !["|", "\\", ".*", ".+", "(?", "[^", "^"].iter().any(|sign| p.contains(sign)) && !p.ends_with('$') && p.contains(char::is_alphanumeric);
        !self.fixed && ["unclosed", "unopened"].iter().any(|e| error.contains(e)) && self.patterns.iter().all(text)
    }

    pub fn matcher(&self, text: bool) -> Result<RegexMatcher, String> {
        let mut b = RegexMatcherBuilder::new();
        b.multi_line(true)
            .unicode(!self.no_unicode)
            .octal(false)
            .case_insensitive(self.ignore_case)
            .case_smart(self.smart_case && !self.ignore_case)
            .word(self.word)
            .whole_line(self.line)
            .fixed_strings(self.fixed)
            // It could never match: the search of a file ends at a NUL byte.
            .ban_byte((!text).then_some(0));
        if self.multiline {
            b.dot_matches_new_line(self.dotall);
        } else {
            b.line_terminator(Some(b'\n')).dot_matches_new_line(false);
        }
        if self.crlf {
            b.crlf(true);
        }
        b.build_many(&self.patterns).map_err(|e| {
            let text = e.to_string();
            let hint = if text.contains("look-around") || text.contains("backreferences") {
                "\nredvig uses Rust regex syntax: no look-around, no backreferences"
            } else if text.contains("\\n") && !self.multiline {
                "\nuse -U to match across lines"
            } else if ["unclosed", "unopened", "repetition operator missing"].iter().any(|e| text.contains(e)) {
                "\nfor plain text use -F"
            } else {
                ""
            };
            format!("{text}{hint}")
        })
    }

    /// What every matching file must contain.
    pub fn query(&self) -> Query {
        let mut parser = regex_syntax::ParserBuilder::new();
        // Weaker conditions are always right, so smart case counts as `-i`.
        parser.utf8(false).multi_line(true).unicode(!self.no_unicode).case_insensitive(self.ignore_case || self.smart_case);
        let one = |p: &String| {
            let text = if self.fixed { regex_syntax::escape(p) } else { p.clone() };
            parser.build().parse(&text).map_or(Query::All, |hir| trigram::query(&hir))
        };
        self.patterns.iter().map(one).reduce(Query::or).unwrap_or(Query::All)
    }
}

#[derive(Default)]
pub struct Outcome {
    pub matched: bool,
    pub failed: bool,
}

/// Results of one group of files.
struct Part {
    /// One buffer per file with output.
    out: Vec<Vec<u8>>,
    err: Vec<String>,
    matched: bool,
    stats: Option<Stats>,
}

const GROUP: usize = 32;

impl Search {
    pub fn run(&self, entries: &[Entry], out: &mut Out, err: &mut dyn io::Write) -> Outcome {
        let mut total = Outcome::default();
        let mut stats = Stats::new();
        let start = std::time::Instant::now();
        let mut any = false;
        // A window at a time: memory stays small, and a full output stops the work.
        'windows: for window in entries.chunks(GROUP * rayon::current_num_threads() * 4) {
            let parts: Vec<Part> = window.par_chunks(GROUP).map(|group| self.group(group)).collect();
            // A search without matches writes nothing, so it would not notice.
            if out.cancel.cancelled() {
                break;
            }
            for part in parts {
                total.matched |= part.matched;
                for line in part.err {
                    total.failed = true;
                    let _ = writeln!(err, "{}: {line}", self.name);
                }
                if let Some(s) = part.stats {
                    stats += &s;
                }
                for file in part.out {
                    if any && !self.between.is_empty() && !out.write(&self.between) || !out.write(&file) {
                        break 'windows;
                    }
                    any = true;
                }
            }
            if self.quiet && total.matched {
                break;
            }
        }
        if matches!(self.printer, Printer::Json(_)) {
            let took = |d: std::time::Duration| {
                serde_json::json!({ "secs": d.as_secs(), "nanos": d.subsec_nanos(), "human": format!("{:.6}s", d.as_secs_f64()) })
            };
            let summary = serde_json::json!({ "type": "summary", "data": { "elapsed_total": took(start.elapsed()), "stats": stats } });
            out.write(format!("{summary}\n").as_bytes());
        }
        total
    }

    fn group(&self, entries: &[Entry]) -> Part {
        let mut part = Part { out: Vec::new(), err: Vec::new(), matched: false, stats: None };
        let mut searcher = self.searcher.build();
        macro_rules! each {
            ($printer:expr, $p:ident => $buffer:expr, $s:ident => $stats:expr) => {{
                let mut printer = $printer;
                for entry in entries {
                    let path = bytes_path(&entry.display());
                    let mut search = |entry: &Entry| {
                        let mut sink = printer.sink_with_path(&self.matcher, &path);
                        let result = self.one(&mut searcher, entry, &mut sink);
                        let matched = sink.has_match();
                        let $s = &sink;
                        let stats: Option<&Stats> = $stats;
                        let stats = stats.cloned();
                        let $p = &mut printer;
                        let text: Vec<u8> = std::mem::take($buffer);
                        (result, matched, stats, text)
                    };
                    let mut found = search(entry);
                    if (found.1 || !found.3.is_empty()) && entry.stale() {
                        found = search(&entry.on_disk());
                        if found.0.as_ref().is_err_and(|e| e.kind() == io::ErrorKind::NotFound) {
                            continue;
                        }
                    }
                    let (result, matched, stats, text) = found;
                    part.matched |= matched;
                    if let Some(s) = &stats {
                        *part.stats.get_or_insert_with(Stats::new) += s;
                    }
                    if let Err(e) = result {
                        part.err.push(format!("{}: {}", path.display(), super::reason(&e)));
                    }
                    if !text.is_empty() {
                        part.out.push(text);
                    }
                    if self.quiet && part.matched {
                        break;
                    }
                }
            }};
        }
        match &self.printer {
            Printer::Lines(b) => each!(b.build_no_color(Vec::new()), p => p.get_mut().get_mut(), _s => None),
            Printer::Summary(b) => each!(b.build_no_color(Vec::new()), p => p.get_mut().get_mut(), _s => None),
            Printer::Json(b) => each!(b.build(Vec::new()), p => p.get_mut(), s => Some(s.stats())),
        }
        part
    }

    fn one<S: grep_searcher::Sink<Error = io::Error>>(&self, searcher: &mut Searcher, entry: &Entry, sink: S) -> io::Result<()> {
        // As ripgrep: a binary file found on the way is left at its first NUL
        // byte; one that was named is searched, but its lines are not shown.
        searcher.set_binary_detection(match (self.text, entry.explicit()) {
            (true, _) => BinaryDetection::none(),
            (false, true) => BinaryDetection::convert(0),
            (false, false) => BinaryDetection::quit(0),
        });
        if let Some((index, i)) = &entry.indexed {
            let i = *i as usize;
            let binary = index.manifest.flags(i) & BINARY != 0;
            if !binary {
                return searcher.search_slice(&self.matcher, index.content(i), sink);
            }
            if !self.text {
                return searcher.search_reader(&self.matcher, index.content(i), sink);
            }
        }
        if entry.explicit() {
            return searcher.search_path(&self.matcher, entry.abs(), sink);
        }
        searcher.search_file(&self.matcher, &open_regular(&entry.abs())?, sink)
    }

    /// Searches the standard input.
    pub fn run_reader(&self, input: &mut dyn io::Read, label: &str, out: &mut Out, err: &mut dyn io::Write) -> Outcome {
        let mut searcher = self.searcher.build();
        searcher.set_binary_detection(if self.text { BinaryDetection::none() } else { BinaryDetection::convert(0) });
        let mut total = Outcome::default();
        macro_rules! one {
            ($printer:expr) => {{
                let mut printer = $printer;
                let mut sink = printer.sink_with_path(&self.matcher, label);
                let result = searcher.search_reader(&self.matcher, input, &mut sink);
                total.matched = sink.has_match();
                (result, printer)
            }};
        }
        let result = match &self.printer {
            Printer::Lines(b) => {
                let (r, p) = one!(b.build_no_color(Vec::new()));
                out.write(&p.into_inner().into_inner());
                r
            }
            Printer::Summary(b) => {
                let (r, p) = one!(b.build_no_color(Vec::new()));
                out.write(&p.into_inner().into_inner());
                r
            }
            Printer::Json(b) => {
                let (r, p) = one!(b.build(Vec::new()));
                out.write(&p.into_inner());
                r
            }
        };
        if let Err(e) = result {
            total.failed = true;
            let _ = writeln!(err, "{}: {label}: {}", self.name, super::reason(&e));
        }
        total
    }
}
