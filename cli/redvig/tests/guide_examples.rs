//! Prints the Kotlin examples of all guides, wrapped as `redvig ide run` wraps
//! code, for the compile check in a real IDE (specs/intellij/guides.md, § Tests).
//! The output is a list of files: a line `//// NAME.kt`, then its content. An
//! example that is not compiled is a line `//// skipped PLACE: REASON`.

#![allow(dead_code)]

#[path = "../src/ide/guide.rs"]
mod guide;
#[path = "../src/ide/script.rs"]
mod script;

/// What guide.rs needs of redvig, for a program without the rest of it.
mod tools {
    pub struct Io {
        pub out: Out,
    }
    pub struct Out(pub Vec<u8>);
    impl Out {
        pub fn write(&mut self, bytes: &[u8]) -> bool {
            self.0.extend_from_slice(bytes);
            true
        }
        pub fn line(&mut self, bytes: &[u8]) -> bool {
            self.write(bytes) && self.write(b"\n")
        }
    }
}

struct Block {
    /// The words after the fence.
    info: &'static str,
    /// The number of its first line in the file.
    line: usize,
    code: String,
}

/// The fenced blocks of an article.
fn blocks(source: &'static str) -> Vec<Block> {
    let mut all: Vec<Block> = vec![];
    let mut open = false;
    for (i, line) in source.lines().enumerate() {
        match line.strip_prefix("```") {
            Some("") if open => open = false,
            Some(info) => {
                open = true;
                all.push(Block { info, line: i + 2, code: String::new() });
            }
            None if open => {
                let code = &mut all.last_mut().unwrap().code;
                code.push_str(line);
                code.push('\n');
            }
            None => {}
        }
    }
    all
}

fn guides() -> impl Iterator<Item = &'static guide::Guide> {
    guide::TOPICS.iter().flat_map(|(_, guides)| guides.iter())
}

fn main() {
    for g in guides() {
        let kotlin = blocks(g.source).into_iter().filter(|b| b.info.starts_with("kotlin"));
        for (i, b) in kotlin.enumerate() {
            if let Some(reason) = b.info.strip_prefix("kotlin skip: ") {
                println!("//// skipped {}.md:{}: {reason}", g.name, b.line);
                continue;
            }
            let name = format!("{}_{}", g.name.replace('-', "_"), i + 1);
            println!("//// {name}.kt");
            // The compiler then names the line in the article, and each example has classes of its own.
            let code = "\n".repeat(b.line - 1) + &b.code;
            print!("package example.{name}_; {}", script::wrap(&code).text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every article is in the list, and the list has nothing else.
    #[cfg(unix)]
    #[test]
    fn every_file_is_listed() {
        let mut files: Vec<String> = std::fs::read_dir("cli/redvig/guides")
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        files.sort();
        let mut listed: Vec<String> = guides().map(|g| format!("{}.md", g.name)).collect();
        listed.sort();
        assert_eq!(files, listed);
    }

    #[test]
    fn articles_have_a_title_and_a_summary() {
        for g in guides() {
            let lines: Vec<&str> = g.text().lines().take(4).collect();
            assert!(lines[0].starts_with("# ") && lines[1].is_empty() && lines[3].is_empty(), "{}: {lines:?}", g.name);
            assert!((20..=110).contains(&g.summary().len()), "{}: the summary has {} bytes", g.name, g.summary().len());
        }
    }

    /// Our previous version is named only in the comment about the origin.
    #[test]
    fn articles_are_about_redvig() {
        for g in guides() {
            let text = g.text().to_lowercase();
            for word in ["steroid", "devrig", "<!--"] {
                assert!(!text.contains(word), "{} has {word}", g.name);
            }
        }
    }

    #[test]
    fn blocks_are_marked() {
        for g in guides() {
            assert_eq!(g.source.lines().filter(|l| l.starts_with("```")).count(), 2 * blocks(g.source).len(), "{}", g.name);
            for b in blocks(g.source) {
                let reason = b.info.strip_prefix("kotlin skip: ").is_some_and(|r| r.len() > 10);
                assert!(["kotlin", "sh", "text"].contains(&b.info) || reason, "{}.md:{}: {}", g.name, b.line, b.info);
            }
        }
    }

    #[test]
    fn references_lead_to_guides() {
        for g in guides() {
            for name in g.text().split("`ide guide ").skip(1).filter_map(|s| s.split('`').next()) {
                assert!(name == "NAME" || guides().any(|g| g.name == name), "{} refers to {name}", g.name);
            }
        }
    }
}
