//! `redvig ide guide`: articles that teach an agent to work with the IDE
//! (specs/intellij/guides.md). They are Markdown files in cli/redvig/guides.

use crate::tools::Io;

pub struct Guide {
    pub name: &'static str,
    /// The file: a comment for us, the title, one line of summary, and the text.
    pub source: &'static str,
}

macro_rules! guides {
    ($($name:literal)*) => {
        &[$(Guide { name: $name, source: include_str!(concat!("../../guides/", $name, ".md")) }),*]
    };
}

/// All guides, in the order of the list.
pub const TOPICS: &[(&str, &[Guide])] = &[
    ("Start here", guides!["start" "connect" "api" "threading" "files" "find-api"]),
    ("Understand code", guides!["navigate" "symbols" "hierarchy" "project-model" "annotations" "vcs"]),
    ("Check code", guides!["inspections" "build" "duplicates" "structural-search"]),
    (
        "Change code",
        guides!["rename" "move" "change-signature" "extract" "inline" "safe-delete" "members" "generate" "format" "structural-replace" "actions"],
    ),
    ("Run and test", guides!["run" "tests" "test-results" "maven" "gradle"]),
    ("Debug", guides!["debug" "breakpoints" "debug-values" "debug-attach"]),
    ("The IDE itself", guides!["screen" "other-ides"]),
];

impl Guide {
    /// What the reader sees: without the comment at the top, which is about the origin of the file.
    pub fn text(&self) -> &'static str {
        match self.source.strip_prefix("<!--").and_then(|s| s.split_once("-->")) {
            Some((_, text)) => text.trim_start(),
            None => self.source,
        }
    }

    pub fn summary(&self) -> &'static str {
        self.text().lines().skip(1).find(|l| !l.is_empty()).unwrap_or_default()
    }
}

pub fn guide(name: Option<&str>, io: &mut Io) -> Result<i32, String> {
    let all = || TOPICS.iter().flat_map(|(_, guides)| guides.iter());
    let Some(name) = name else {
        let width = all().map(|g| g.name.len()).max().unwrap_or(0);
        for (topic, guides) in TOPICS {
            io.out.line(topic.as_bytes());
            for g in *guides {
                io.out.line(format!("  {:width$}  {}", g.name, g.summary()).as_bytes());
            }
        }
        io.out.line(b"Read one with: ide guide NAME");
        return Ok(0);
    };
    let found = all().find(|g| g.name == name);
    let guide = found.ok_or_else(|| format!("no guide {name}; `ide guide` lists them"))?;
    io.out.write(guide.text().as_bytes());
    Ok(0)
}
