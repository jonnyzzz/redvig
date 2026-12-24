//! The languages of the symbol index. One is a grammar, a query file, and a line in [`LANGUAGES`];
//! what the captures of a query mean is in specs/cli/symbols.md, § A language.

use std::sync::{LazyLock, OnceLock};

use sha2::{Digest, Sha256};
use tree_sitter::Query;
use tree_sitter_language::LanguageFn;

use super::table::Kind;

/// What an import names, and so what a package is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Imports {
    /// Declarations and packages, as in Java.
    Packages,
    /// Files, as in C. There the directory of a file stands for its package.
    Files,
}

pub struct Language {
    pub name: &'static str,
    extensions: &'static [&'static str],
    pub imports: Imports,
    grammar: LanguageFn,
    query: &'static str,
    compiled: OnceLock<Option<Compiled>>,
}

const fn language(
    name: &'static str,
    extensions: &'static [&'static str],
    imports: Imports,
    grammar: LanguageFn,
    query: &'static str,
) -> Language {
    Language { name, extensions, imports, grammar, query, compiled: OnceLock::new() }
}

/// The index stores a language by its place here.
pub static LANGUAGES: [Language; 2] = [
    language("java", &["java"], Imports::Packages, tree_sitter_java::LANGUAGE, include_str!("languages/java.scm")),
    language("c", &["c", "h"], Imports::Files, tree_sitter_c::LANGUAGE, include_str!("languages/c.scm")),
];

/// What a capture of a query means.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Capture {
    // Regions.
    Def,
    /// A declaration that is never inside of another one, whatever the parser made of an error.
    Top,
    Param,
    Scope,
    Skip,
    // Marks of the innermost declaration.
    Body,
    Annotation,
    Private,
    // Names.
    Name(Kind),
    Local,
    Package,
    Path,
    Static,
    Wildcard,
    // References.
    /// `true` for a name that cannot be a local variable.
    Ref(super::table::RefKind, bool),
    Ignore,
}

pub struct Compiled {
    pub language: tree_sitter::Language,
    pub query: Query,
    pub captures: Vec<Capture>,
}

impl Language {
    /// `None` for a query that does not fit its grammar, which the tests exclude.
    pub fn compiled(&self) -> Option<&Compiled> {
        self.compiled.get_or_init(|| self.compile().ok()).as_ref()
    }

    fn compile(&self) -> Result<Compiled, String> {
        let language = tree_sitter::Language::new(self.grammar);
        let query = Query::new(&language, self.query).map_err(|e| e.to_string())?;
        let captures = query.capture_names().iter().map(|n| capture(n).ok_or_else(|| format!("@{n}"))).collect::<Result<_, _>>()?;
        Ok(Compiled { language, query, captures })
    }
}

fn capture(name: &str) -> Option<Capture> {
    use super::table::RefKind;
    if let Some(kind) = name.strip_prefix("name.") {
        return Kind::named(kind).map(Capture::Name);
    }
    let (first, member) = name.strip_suffix(".member").map_or((name, false), |n| (n, true));
    Some(match first {
        "def" => Capture::Def,
        "top" => Capture::Top,
        "param" => Capture::Param,
        "scope" => Capture::Scope,
        "skip" => Capture::Skip,
        "body" => Capture::Body,
        "annotation" => Capture::Annotation,
        "private" => Capture::Private,
        "local" => Capture::Local,
        "package" => Capture::Package,
        "path" => Capture::Path,
        "static" => Capture::Static,
        "wildcard" => Capture::Wildcard,
        "ignore" => Capture::Ignore,
        kind => Capture::Ref(RefKind::named(kind)?, member),
    })
}

/// The number of the language of a file, by its extension.
pub fn of(path: &[u8]) -> Option<usize> {
    let name = path.rsplit(|b| *b == b'/').next()?;
    let dot = name.iter().rposition(|b| *b == b'.')?;
    LANGUAGES.iter().position(|l| l.extensions.iter().any(|e| e.as_bytes() == &name[dot + 1..]))
}

/// Changes with everything that decides what the index holds, so that a new
/// redvig does not read the symbols of an old one.
pub static FINGERPRINT: LazyLock<u64> = LazyLock::new(|| {
    let mut hash = Sha256::new();
    hash.update(super::extract::VERSION.to_le_bytes());
    for l in &LANGUAGES {
        let g = tree_sitter::Language::new(l.grammar);
        hash.update(format!("{}\0{:?}\0{}\0{}\0{}\0", l.name, l.extensions, g.node_kind_count(), g.parse_state_count(), l.query));
    }
    u64::from_le_bytes(hash.finalize()[..8].try_into().unwrap_or_default())
});

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_queries_fit_the_grammars() {
        for l in &LANGUAGES {
            assert_eq!(l.compile().err(), None, "{}", l.name);
        }
        assert_eq!(of(b"a.b/C.java"), Some(0));
        assert_eq!((of(b"x/y.h"), of(b"java"), of(b"a.java/b")), (Some(1), None, None));
    }
}
