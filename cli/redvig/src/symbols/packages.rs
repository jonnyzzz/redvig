//! The package of a file. The table has only what the file itself says. What also depends on other
//! files, such as `go.mod` and `__init__.py`, is read from the disk when it is asked for, so it is never old.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::index::{join, path_bytes, read_regular};

/// Where the package of a language is named.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Naming {
    /// In the file, as in Java.
    Source,
    /// Nowhere: the directory is the package.
    Directory,
    /// `package` in the file, and the import path from the `go.mod` above it.
    GoMod,
    /// The directories with an `__init__.py`.
    InitFiles,
    /// The crate from the `Cargo.toml` above the file, and the module from its path.
    Cargo,
    /// The name in the `package.json` above the file, and the directory below it.
    Npm,
}

/// The package of a file, by all its names.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub struct Package {
    /// What an import calls it.
    pub name: Option<Vec<u8>>,
    /// Where it is. `None` where a package can be in many directories, as in Java.
    pub dir: Option<Vec<u8>>,
    /// What a Go file calls it.
    pub declared: Option<Vec<u8>>,
    /// Between the parts of `name`.
    separator: &'static [u8],
}

/// Whether `name` is `outer` or below it.
fn within(name: &[u8], outer: &[u8], separator: &[u8]) -> bool {
    name.strip_prefix(outer).is_some_and(|rest| rest.is_empty() || rest.starts_with(separator))
}

impl Package {
    /// The best name to show.
    pub fn title(&self) -> &[u8] {
        self.name.as_deref().or(self.dir.as_deref()).unwrap_or(b"(no package)")
    }

    /// Whether this is its directory or the name in an import.
    pub fn is(&self, wanted: &[u8]) -> bool {
        self.name.as_deref() == Some(wanted) || self.dir.as_deref() == Some(wanted)
    }

    pub fn is_declared(&self, wanted: &[u8]) -> bool {
        self.declared.as_deref() == Some(wanted)
    }

    /// Whether it is this package or one below it.
    pub fn is_in(&self, wanted: &[u8]) -> bool {
        self.name.as_ref().is_some_and(|n| within(n, wanted, self.separator))
            || self.dir.as_ref().is_some_and(|d| within(d, wanted, b"/"))
            || self.is_declared(wanted)
    }

    pub fn names(&self) -> impl Iterator<Item = &[u8]> {
        let unnamed = (self.name.is_none() && self.dir.is_none()).then_some(&b""[..]);
        [&self.name, &self.dir, &self.declared].into_iter().filter_map(|n| n.as_deref()).chain(unnamed)
    }
}

/// The path of the module in the text of a `go.mod`.
fn module(text: &str) -> Option<String> {
    let mut words = text.lines().flat_map(|l| l.split("//").next().unwrap_or_default().split_whitespace());
    words.find(|w| *w == "module" || *w == "module(")?;
    let name = words.find(|w| *w != "(")?;
    Some(name.trim_matches(['"', '`', '(', ')']).to_string())
}

/// What a `Cargo.toml` says.
#[derive(Clone, Default)]
struct Cargo {
    /// Of the library, or else of the package. `None` for a workspace alone.
    name: Option<String>,
    /// The library is not at `src/lib.rs`, so the paths do not tell the modules.
    moved: bool,
}

fn cargo(text: &str) -> Cargo {
    let (mut out, mut section, mut library) = (Cargo::default(), "", false);
    for line in text.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[') {
            section = name.split(']').next().unwrap_or_default().trim();
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        let quote = value.trim_start().chars().next().filter(|c| *c == '"' || *c == '\'');
        let Some(value) = quote.and_then(|q| value.split(q).nth(1)) else { continue };
        match (section, key.trim()) {
            ("lib", "name") => (out.name, library) = (Some(value.to_string()), true),
            ("package", "name") if !library => out.name = Some(value.replace('-', "_")),
            ("lib", "path") => out.moved = value.trim_start_matches("./") != "src/lib.rs",
            _ => {}
        }
    }
    out
}

/// `src/a/b.rs` of the crate `shop` is `shop::a::b`. Each program, test, and example is a crate of its own.
fn rust_module(cargo: &Cargo, path: &str) -> Option<String> {
    let parts: Vec<&str> = path.strip_suffix(".rs")?.split('/').collect();
    let (name, mut rest) = match &parts[..] {
        ["src", "bin", name, rest @ ..] | ["tests" | "examples" | "benches", name, rest @ ..] => (name.replace('-', "_"), rest),
        ["src", rest @ ..] if !cargo.moved => (cargo.name.clone()?, rest),
        _ => return None,
    };
    match rest {
        // `tests/common/mod.rs` is a part of each test that wants it.
        ["mod"] => return None,
        ["lib" | "main"] => rest = &[],
        [inner @ .., "mod"] => rest = inner,
        _ => {}
    }
    Some([&[name.as_str()], rest].concat().join("::"))
}

/// Finds the names that packages have from the files around them.
pub struct Packages {
    root: PathBuf,
    /// The root of a repository. Above it is another project; above any other directory there may be more of this one.
    whole: bool,
    /// What is in the directories that were looked at, relative to the root: the module of a `go.mod`, a `Cargo.toml`, the name
    /// in a `package.json`, and whether there is an `__init__.py`.
    modules: Mutex<HashMap<Vec<u8>, Option<String>>>,
    crates: Mutex<HashMap<Vec<u8>, Option<Cargo>>>,
    npm: Mutex<HashMap<Vec<u8>, Option<String>>>,
    inits: Mutex<HashMap<Vec<u8>, bool>>,
}

fn parent(dir: &[u8]) -> &[u8] {
    dir.iter().rposition(|b| *b == b'/').map_or(b"", |i| &dir[..i])
}

fn has_init(dir: &Path) -> bool {
    dir.join("__init__.py").is_file() || dir.join("__init__.pyi").is_file()
}

fn read(path: &Path) -> Option<String> {
    String::from_utf8(read_regular(path).ok()?).ok()
}

fn module_of(dir: &Path) -> Option<String> {
    module(&read(&dir.join("go.mod"))?)
}

fn cargo_of(dir: &Path) -> Option<Cargo> {
    Some(cargo(&read(&dir.join("Cargo.toml"))?))
}

/// One without a name only sets options for a directory.
fn npm_of(dir: &Path) -> Option<String> {
    let text = read_regular(&dir.join("package.json")).ok()?;
    let json: serde_json::Value = serde_json::from_slice(&text).ok()?;
    json.get("name")?.as_str().filter(|n| !n.is_empty()).map(String::from)
}

impl Packages {
    pub fn new(root: &Path) -> Packages {
        let whole = root.join(".git").exists();
        Packages { root: root.to_path_buf(), whole, modules: Mutex::default(), crates: Mutex::default(), npm: Mutex::default(), inits: Mutex::default() }
    }

    fn known<T: Clone>(&self, all: &Mutex<HashMap<Vec<u8>, T>>, dir: &[u8], look: fn(&Path) -> T) -> T {
        if let Some(known) = all.lock().unwrap_or_else(|e| e.into_inner()).get(dir) {
            return known.clone();
        }
        let found = look(&join(&self.root, dir));
        all.lock().unwrap_or_else(|e| e.into_inner()).insert(dir.to_vec(), found.clone());
        found
    }

    /// What is found in the nearest directory above `dir`, and the path from there to `dir`.
    fn nearest<T: Clone>(&self, all: &Mutex<HashMap<Vec<u8>, Option<T>>>, dir: &[u8], look: fn(&Path) -> Option<T>) -> Option<(T, Vec<u8>)> {
        let mut at = dir;
        loop {
            if let Some(found) = self.known(all, at, look) {
                return Some((found, dir[at.len()..].strip_prefix(b"/").unwrap_or(&dir[at.len()..]).to_vec()));
            }
            if at.is_empty() {
                break;
            }
            at = parent(at);
        }
        if self.whole {
            return None;
        }
        let (above, found) = self.root.ancestors().skip(1).find_map(|a| Some((a, look(a)?)))?;
        Some((found, path_bytes(&join(self.root.strip_prefix(above).ok()?, dir))))
    }

    /// The import path of a directory: of the nearest module above it, or below `vendor`.
    fn import_path(&self, dir: &[u8]) -> Option<Vec<u8>> {
        let found = self.nearest(&self.modules, dir, module_of);
        let below = found.as_ref().map_or(dir, |f| &f.1);
        let vendor = b"/vendor/";
        let slashed = [b"/", below].concat();
        if let Some(i) = slashed.windows(vendor.len()).rposition(|w| w == vendor) {
            return Some(slashed[i + vendor.len()..].to_vec());
        }
        let (module, below) = found?;
        Some(if below.is_empty() { module.into_bytes() } else { [module.as_bytes(), b"/", &below].concat() })
    }

    /// The npm package that a file is in, and its path there.
    pub fn npm(&self, path: &[u8]) -> Option<(String, Vec<u8>)> {
        let dir = parent(path);
        let (name, below) = self.nearest(&self.npm, dir, npm_of)?;
        let file = path[dir.len()..].strip_prefix(b"/").unwrap_or(&path[dir.len()..]);
        Some((name, if below.is_empty() { file.to_vec() } else { [&below[..], b"/", file].concat() }))
    }

    fn rust_module(&self, dir: &[u8], path: &[u8]) -> Option<Vec<u8>> {
        let (cargo, below) = self.nearest(&self.crates, dir, cargo_of)?;
        let file = &path[path.len() - path.iter().rev().take_while(|b| **b != b'/').count()..];
        let path = String::from_utf8(if below.is_empty() { file.to_vec() } else { [&below[..], b"/", file].concat() }).ok()?;
        rust_module(&cargo, &path).map(String::into_bytes)
    }

    /// The dotted name of a directory with an `__init__.py`.
    fn dotted(&self, dir: &[u8]) -> Option<Vec<u8>> {
        let mut names: Vec<Vec<u8>> = Vec::new();
        let mut at = dir;
        while !at.is_empty() && self.known(&self.inits, at, has_init) {
            names.push(at[parent(at).len()..].strip_prefix(b"/").unwrap_or(at).to_vec());
            at = parent(at);
        }
        if at.is_empty() && !self.whole {
            let above = self.root.ancestors().take_while(|a| has_init(a));
            names.extend(above.filter_map(|a| a.file_name()).map(|n| n.to_string_lossy().into_owned().into_bytes()));
        }
        names.reverse();
        (!names.is_empty()).then(|| names.join(&b'.'))
    }

    /// The package of a file, by its path and by what it says.
    pub fn of(&self, naming: Naming, path: &[u8], declared: Option<&[u8]>) -> Package {
        let dir = parent(path);
        let place = Some(if dir.is_empty() { b".".to_vec() } else { dir.to_vec() });
        match naming {
            Naming::Source => Package { name: declared.map(<[u8]>::to_vec), separator: b".", ..Package::default() },
            Naming::Directory => Package { dir: place, ..Package::default() },
            Naming::InitFiles => Package { name: self.dotted(dir), dir: place, declared: None, separator: b"." },
            Naming::Npm => {
                let name = self.npm(path).map(|(name, below)| match parent(&below) {
                    b"" => name.into_bytes(),
                    dir => [name.as_bytes(), b"/", dir].concat(),
                });
                Package { name, dir: place, declared: None, separator: b"/" }
            }
            Naming::Cargo => Package { name: self.rust_module(dir, path), dir: place, declared: None, separator: b"::" },
            Naming::GoMod => {
                let mut name = self.import_path(dir);
                // Tests from outside are a package of their own, in the same directory.
                if path.ends_with(b"_test.go") && declared.is_some_and(|d| d.ends_with(b"_test")) {
                    name.iter_mut().for_each(|n| n.extend_from_slice(b"_test"));
                }
                Package { name, dir: place, declared: declared.map(<[u8]>::to_vec), separator: b"/" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn module() {
        for (text, name) in [
            ("module example.org/shop\n\ngo 1.24\n", Some("example.org/shop")),
            ("// module no\nmodule \"example.org/shop\" // Deprecated\r\n", Some("example.org/shop")),
            ("go 1.24\nmodule (\n\texample.org/shop\n)\n", Some("example.org/shop")),
            ("go 1.24\n", None),
            ("module", None),
            ("", None),
        ] {
            assert_eq!(super::module(text).as_deref(), name, "{text}");
        }
    }

    #[test]
    fn crates() {
        let plain = super::cargo("[workspace]\nmembers = [\"a\"]\n[package] # it\nname = 'big-shop' # big\nversion = \"1\"\n[dependencies]\nname = \"no\"\n");
        for (path, name) in [
            ("src/lib.rs", Some("big_shop")),
            ("src/main.rs", Some("big_shop")),
            ("src/a/mod.rs", Some("big_shop::a")),
            ("src/a/b.rs", Some("big_shop::a::b")),
            ("src/bin/till-tool.rs", Some("till_tool")),
            ("src/bin/till/main.rs", Some("till")),
            ("src/bin/till/bell.rs", Some("till::bell")),
            ("tests/ring.rs", Some("ring")),
            ("tests/common/mod.rs", None),
            ("build.rs", None),
        ] {
            assert_eq!(super::rust_module(&plain, path).as_deref(), name, "{path}");
        }
        assert_eq!(super::cargo("[lib]\nname = \"shop\"\npath = \"src/lib.rs\"\n[package]\nname = \"rust-shop\"\n").name.as_deref(), Some("shop"));
        let moved = super::cargo("[package]\nname = \"shop\"\n[lib]\npath = \"lib.rs\"\n");
        assert_eq!((super::rust_module(&moved, "src/a.rs"), super::rust_module(&moved, "lib.rs")), (None, None));
        assert_eq!(super::rust_module(&super::cargo("[workspace]\n"), "src/lib.rs"), None);
    }
}
