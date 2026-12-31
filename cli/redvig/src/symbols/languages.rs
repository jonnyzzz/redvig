//! The languages of the symbol index. One is a grammar, a query file, and a line in [`LANGUAGES`];
//! what the captures of a query mean is in specs/cli/symbols.md, § A language.

use std::ops::Range;
use std::sync::{LazyLock, OnceLock};

use grep_matcher::{Captures, Matcher};
use grep_regex::{RegexMatcher, RegexMatcherBuilder};
use sha2::{Digest, Sha256};
use tree_sitter::Query;
use tree_sitter_language::LanguageFn;

use super::packages::Naming;
use super::table::Kind;

/// What an import names, and so what a package is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Imports {
    /// Declarations and packages, as in Java.
    Packages,
    /// Files, as in C. Here and below, the directory of a file stands for its package.
    Files,
    /// Directories, as in Go.
    Directories,
    /// Files without their extension, or directories with an index file, as in Python and JavaScript.
    Modules,
}

pub struct Language {
    pub name: &'static str,
    extensions: &'static [&'static str],
    pub imports: Imports,
    pub naming: Naming,
    grammar: LanguageFn,
    query: &'static str,
    compiled: OnceLock<Option<Compiled>>,
}

const fn language(
    name: &'static str,
    extensions: &'static [&'static str],
    imports: Imports,
    naming: Naming,
    grammar: LanguageFn,
    query: &'static str,
) -> Language {
    Language { name, extensions, imports, naming, grammar, query, compiled: OnceLock::new() }
}

/// The index stores a language by its place here.
pub static LANGUAGES: [Language; 11] = [
    language("java", &["java"], Imports::Packages, Naming::Source, tree_sitter_java::LANGUAGE, include_str!("languages/java.scm")),
    language("c", &["c", "h"], Imports::Files, Naming::Directory, tree_sitter_c::LANGUAGE, include_str!("languages/c.scm")),
    language("go", &["go"], Imports::Directories, Naming::GoMod, tree_sitter_go::LANGUAGE, include_str!("languages/go.scm")),
    language("python", &["py", "pyi"], Imports::Modules, Naming::InitFiles, tree_sitter_python::LANGUAGE, include_str!("languages/python.scm")),
    language("javascript", &["js", "jsx", "mjs", "cjs"], Imports::Modules, Naming::Npm, tree_sitter_javascript::LANGUAGE, include_str!("languages/javascript.scm")),
    language("rust", &["rs"], Imports::Modules, Naming::Cargo, tree_sitter_rust::LANGUAGE, include_str!("languages/rust.scm")),
    // Two grammars: `<T>x` is a cast in one, and an element in the other.
    language("typescript", &["ts", "mts", "cts"], Imports::Modules, Naming::Npm, tree_sitter_typescript::LANGUAGE_TYPESCRIPT, include_str!("languages/typescript.scm")),
    language("typescript", &["tsx"], Imports::Modules, Naming::Npm, tree_sitter_typescript::LANGUAGE_TSX, include_str!("languages/typescript.scm")),
    language("cpp", &["cpp", "cc", "cxx", "c++", "hpp", "hh", "hxx", "h++", "inl", "ipp", "tpp"], Imports::Files, Naming::Directory, tree_sitter_cpp::LANGUAGE, include_str!("languages/cpp.scm")),
    language("kotlin", &["kt", "kts"], Imports::Packages, Naming::Source, tree_sitter_kt::LANGUAGE, include_str!("languages/kotlin.scm")),
    language("csharp", &["cs", "csx"], Imports::Packages, Naming::Source, tree_sitter_c_sharp::LANGUAGE, include_str!("languages/csharp.scm")),
];

/// A line that only C++ has. Without one, as with macros alone, a header is read as C.
static CPP_HEADER: LazyLock<Option<RegexMatcher>> = LazyLock::new(|| {
    let line = r"(?m)^[ \t]*(namespace([ \t]+[A-Za-z_][\w:]*)?[ \t\r]*(\{|$)|template[ \t]*<|class[ \t]+([A-Z_]+[ \t]+)?[A-Za-z_][\w:]*([ \t]+final)?[ \t\r]*(;|:|\{|$)|(public|private|protected)[ \t]*:|using[ \t]+(namespace[ \t]|\w+[ \t]*=))";
    RegexMatcherBuilder::new().unicode(false).build(line).ok()
});

/// What a capture of a query means.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Capture {
    // Regions.
    Def,
    /// A declaration that is never inside of another one, whatever the parser made of an error.
    Top,
    /// A declaration that belongs to what is around the innermost one, such as a field that a constructor declares.
    Outer,
    Param,
    /// `true` where a name counts from the beginning of the scope, and not only after its declaration.
    Scope(bool),
    /// A pattern that is assigned to, and declares nothing.
    Assigned,
    /// The body of a type: a scope with names that others can use, and no locals.
    Members,
    /// A part of the innermost scope where its names do not count, such as the default value of a parameter.
    Outside,
    /// The names declared in it count only after it: `x := x + 1`.
    After,
    /// The names declared in it count in the whole function: `var` in JavaScript.
    Hoisted,
    /// Where the names of a `Hoisted` count.
    Function,
    /// The path of an import: its parts can be packages, but also types.
    Parts,
    /// The parser did not understand it, so no name in it is taken for a local.
    Doubt,
    /// Code that the parser skipped: each word in it can be a use.
    Words,
    Skip,
    // Marks of the innermost declaration.
    Body,
    Annotation,
    Private,
    /// The type that a declaration outside of it belongs to, as in `func (s *Shop) Open()`.
    /// `true` for `a::b::c`, where the last name is that of the declaration.
    Owner(bool),
    // Names.
    Name(Kind),
    Local,
    /// In the innermost scope, the name means what the file or another one declares: `global x`.
    Global,
    /// In the innermost scope, the name means what the scope around it says: `nonlocal x`.
    Nonlocal,
    Package,
    /// `true` where its last part is a name: `"example.org/pkg/shop"` in Go.
    Path(bool),
    Static,
    Wildcard,
    /// An import of one name; one inside of another adds to its path.
    Bind,
    /// From which module.
    BindFrom,
    /// What it is called there.
    BindItem,
    /// Both, where the parser gives one path: `a.b.C`.
    BindPath,
    /// What it is called here, if that differs, or for a whole module.
    BindName,
    // References.
    /// `true` for a name that cannot be a local variable.
    Ref(super::table::RefKind, bool),
    /// A use, whatever else the name is: `{ size }` declares a variable, and reads a property.
    Use,
    Ignore,
}

pub struct Compiled {
    pub language: tree_sitter::Language,
    pub query: Query,
    /// `None` for a capture that only a predicate reads: its name begins with `_`.
    pub captures: Vec<Option<Capture>>,
}

/// Macros at places where the grammar of C++ has none, each in the only group:
/// `class EXPORT Shop {`, `NAMESPACE_BEGIN` before a declaration, `int size GUARDED_BY(lock);`, and those of parameters.
static CPP_MACROS: LazyLock<Vec<RegexMatcher>> = LazyLock::new(|| {
    let name = r"[A-Z][A-Z0-9]*_[A-Z0-9_]*(?:\([^()\n]*\))?";
    let gap = r"(?:\s|//[^\n]*\n|/\*(?:[^*]|\*+[^*/])*\*+/)+";
    // Any name but `final`: in `class HTTP_CLIENT final {`, the class is HTTP_CLIENT.
    let class = r"[A-Za-eg-z_]\w*|f(?:[A-Za-hj-z0-9_]\w*)?|fi(?:[A-Za-mo-z0-9_]\w*)?|fin(?:[b-zA-Z0-9_]\w*)?|fina(?:[A-Za-km-z0-9_]\w*)?|final\w+";
    let first = "extern|static|inline|constexpr|virtual|explicit|class|struct|union|enum|template|friend|using|typedef|namespace|public|private|protected|void|bool|int|char|auto|unsigned";
    [
        format!(r"\b(?:class|struct|union)\s+({name}(?:\s+{name})*)\s+(?:\[\[[^\]\n]*\]\]\s*)*(?:{class})(?:<[^\n{{;]*>)?(?:\s+final)?\s*(?::[^:]|\{{)"),
        format!(r"(?m)^[ \t]*({name}(?:\s+{name})*){gap}(?:{first})\b"),
        r"\w[\]\w]*\s+([A-Z_]*GUARDED_BY\([^()\n]*\))".to_string(),
        // `char* absl_nonnull name` and `const T& value LIFETIME_BOUND)`
        r"[*&]\s*(\w*(?:nonnull|nullable|nullability_unknown|NONNULL|NULLABLE|Nonnull|Nullable))\s+\w".to_string(),
        r"[\w>*&][ \t]+[*&]?\w+[ \t]+([A-Z][A-Z0-9]*_[A-Z0-9_]*)[ \t]*[,)]".to_string(),
    ]
    .iter()
    .filter_map(|r| RegexMatcherBuilder::new().unicode(false).build(r).ok())
    .collect()
});

/// The parser reads `\$${name}` as text, not as a dollar sign and a name.
static KOTLIN_ESCAPES: LazyLock<Vec<RegexMatcher>> =
    LazyLock::new(|| RegexMatcherBuilder::new().build(r"(\\\$)\$[{\w`]").into_iter().collect());

/// Languages that use the declarations of each other.
const TOGETHER: [&[&str]; 3] = [&["java", "kotlin"], &["javascript", "typescript"], &["c", "cpp"]];

/// Other names for a language, those of `rg -t` among them.
const SHORT: [(&str, &[&str]); 8] =
    [("python", &["py"]), ("javascript", &["js", "jsx"]), ("rust", &["rs"]), ("typescript", &["ts", "tsx"]), ("go", &["golang"]), ("cpp", &["c++"]), ("kotlin", &["kt", "kts"]), ("csharp", &["cs", "c#"])];

/// The full name of a language, or the message for one that is not known.
pub fn by_name(name: &str) -> Result<&'static str, String> {
    let name = &*name.trim().to_lowercase();
    let short = |full: &str| SHORT.iter().find(|s| s.0 == full).map_or(&[][..], |s| s.1);
    if let Some(l) = LANGUAGES.iter().find(|l| l.name == name || short(l.name).contains(&name)) {
        return Ok(l.name);
    }
    let mut known: Vec<String> = LANGUAGES
        .iter()
        .map(|l| if short(l.name).is_empty() { l.name.to_string() } else { format!("{} ({})", l.name, short(l.name).join(", ")) })
        .collect();
    known.dedup();
    Err(format!("unknown language {name}; known are {}", known.join(", ")))
}

impl Language {
    pub fn goes_with(&self, other: &Language) -> bool {
        self.name == other.name || TOGETHER.iter().any(|t| t.contains(&self.name) && t.contains(&other.name))
    }

    /// `None` for a query that does not fit its grammar, which the tests exclude.
    pub fn compiled(&self) -> Option<&Compiled> {
        self.compiled.get_or_init(|| self.compile().ok()).as_ref()
    }

    /// What the parser must not see, because it would not understand the declaration around it.
    pub fn hidden(&self, text: &[u8]) -> Vec<Range<usize>> {
        if self.name == "csharp" {
            return super::branches::between(text);
        }
        if self.name == "c" {
            return super::kernel::annotations(text);
        }
        let mut out = Vec::new();
        let patterns = match self.name {
            "cpp" => &CPP_MACROS[..],
            "kotlin" => &KOTLIN_ESCAPES[..],
            _ => &[],
        };
        for macros in patterns {
            let Ok(mut groups) = macros.new_captures() else { continue };
            let mut at = 0;
            while macros.captures_at(text, at, &mut groups).unwrap_or(false) {
                let Some(found) = groups.get(1) else { break };
                out.push(found.start()..found.end());
                at = found.end();
            }
        }
        out
    }

    fn compile(&self) -> Result<Compiled, String> {
        let language = tree_sitter::Language::new(self.grammar);
        let query = Query::new(&language, self.query).map_err(|e| e.to_string())?;
        let captures = query.capture_names().iter().map(|n| if n.starts_with('_') { Ok(None) } else { capture(n).map(Some).ok_or_else(|| format!("@{n}")) }).collect::<Result<_, _>>()?;
        Ok(Compiled { language, query, captures })
    }
}

fn capture(name: &str) -> Option<Capture> {
    use super::table::RefKind;
    if let Some(kind) = name.strip_prefix("name.") {
        return Kind::named(kind).map(Capture::Name);
    }
    if let Some(rest) = name.strip_prefix("scope") {
        return ["", ".whole"].iter().position(|r| *r == rest).map(|whole| Capture::Scope(whole == 1));
    }
    let (first, member) = name.strip_suffix(".member").map_or((name, false), |n| (n, true));
    Some(match first {
        "def" => Capture::Def,
        "top" => Capture::Top,
        "def.outer" => Capture::Outer,
        "param" => Capture::Param,
        "skip" => Capture::Skip,
        "body" => Capture::Body,
        "annotation" => Capture::Annotation,
        "private" => Capture::Private,
        "owner" => Capture::Owner(false),
        "owners" => Capture::Owner(true),
        "assigned" => Capture::Assigned,
        "members" => Capture::Members,
        "outside" => Capture::Outside,
        "after" => Capture::After,
        "hoisted" => Capture::Hoisted,
        "function" => Capture::Function,
        "parts" => Capture::Parts,
        "doubt" => Capture::Doubt,
        "words" => Capture::Words,
        "local" => Capture::Local,
        "global" => Capture::Global,
        "nonlocal" => Capture::Nonlocal,
        "use" => Capture::Use,
        "part" => Capture::Ref(RefKind::Path, true),
        "package" => Capture::Package,
        "path" => Capture::Path(member),
        "bind" => Capture::Bind,
        "bind.from" => Capture::BindFrom,
        "bind.item" => Capture::BindItem,
        "bind.path" => Capture::BindPath,
        "bind.name" => Capture::BindName,
        "static" => Capture::Static,
        "wildcard" => Capture::Wildcard,
        "ignore" => Capture::Ignore,
        kind => Capture::Ref(RefKind::named(kind)?, member),
    })
}

/// The number of the language of a file, by its extension; the text tells whether a `.h` is C++.
pub fn of(path: &[u8], text: &[u8]) -> Option<usize> {
    let cpp = || CPP_HEADER.as_ref().is_some_and(|m| m.is_match(text).unwrap_or(false));
    if path.ends_with(b".h") && cpp() { by_extension(b".cpp") } else { by_extension(path) }
}

/// Whether a file has a known language.
pub fn is_source(path: &[u8]) -> bool {
    by_extension(path).is_some()
}

fn by_extension(path: &[u8]) -> Option<usize> {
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
        assert_eq!(by_extension(b"a.b/C.java"), Some(0));
        assert_eq!((by_extension(b"x/y.h"), by_extension(b"java"), by_extension(b"a.java/b")), (Some(1), None, None));
        let header = |text: &str| of(b"x/y.h", text.as_bytes()).map(|l| LANGUAGES[l].name);
        for c in ["", "struct class { int template; };\n", " * class of\n", "#ifdef __cplusplus\nextern \"C\" {\n#endif\n", "int private;\n"] {
            assert_eq!(header(c), Some("c"), "{c}");
        }
        for cpp in ["\nnamespace a::b {\r\n", "namespace\n{\n", "template <class T>\n", "class EXPORT Shop final : Base {\n", " class Later;\r\n", "using Items = int;\n", "public:\n"] {
            assert_eq!(header(cpp), Some("cpp"), "{cpp}");
        }
    }
}
