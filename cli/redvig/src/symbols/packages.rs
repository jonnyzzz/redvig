//! The package of a file. The table has only what the file itself says. What also depends on other
//! files, `go.mod` and `__init__.py`, is read from the disk when it is asked for, so it is never old.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::index::join;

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
}

/// Whether `name` is `outer` or below it.
fn within(name: &[u8], outer: &[u8], separator: u8) -> bool {
    name.strip_prefix(outer).is_some_and(|rest| rest.first().is_none_or(|b| *b == separator))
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
        let separator = if self.declared.is_some() { b'/' } else { b'.' };
        self.name.as_ref().is_some_and(|n| within(n, wanted, separator))
            || self.dir.as_ref().is_some_and(|d| within(d, wanted, b'/'))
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

/// Finds the names that packages have from the files around them.
pub struct Packages {
    root: PathBuf,
    /// The root of a repository. Above it is another project; above any other directory there may be more of this one.
    whole: bool,
    /// The directories that were looked at, relative to the root: the module of a `go.mod`, and whether there is an `__init__.py`.
    modules: Mutex<HashMap<Vec<u8>, Option<String>>>,
    inits: Mutex<HashMap<Vec<u8>, bool>>,
}

fn parent(dir: &[u8]) -> &[u8] {
    dir.iter().rposition(|b| *b == b'/').map_or(b"", |i| &dir[..i])
}

fn has_init(dir: &Path) -> bool {
    dir.join("__init__.py").is_file() || dir.join("__init__.pyi").is_file()
}

fn module_of(dir: &Path) -> Option<String> {
    module(&fs::read_to_string(dir.join("go.mod")).ok()?)
}

impl Packages {
    pub fn new(root: &Path) -> Packages {
        let whole = root.join(".git").exists();
        Packages { root: root.to_path_buf(), whole, modules: Mutex::default(), inits: Mutex::default() }
    }

    fn known<T: Clone>(&self, all: &Mutex<HashMap<Vec<u8>, T>>, dir: &[u8], look: fn(&Path) -> T) -> T {
        if let Some(known) = all.lock().unwrap_or_else(|e| e.into_inner()).get(dir) {
            return known.clone();
        }
        let found = look(&join(&self.root, dir));
        all.lock().unwrap_or_else(|e| e.into_inner()).insert(dir.to_vec(), found.clone());
        found
    }

    /// The import path of a directory: of the nearest module above it, or below `vendor`.
    fn import_path(&self, dir: &[u8]) -> Option<Vec<u8>> {
        let mut at = dir;
        loop {
            let rest = dir[at.len()..].strip_prefix(b"/").unwrap_or(&dir[at.len()..]);
            if !rest.is_empty() && (at == b"vendor" || at.ends_with(b"/vendor")) {
                return Some(rest.to_vec());
            }
            if let Some(module) = self.known(&self.modules, at, module_of) {
                return Some(if rest.is_empty() { module.into_bytes() } else { [module.as_bytes(), b"/", rest].concat() });
            }
            if at.is_empty() {
                break;
            }
            at = parent(at);
        }
        if self.whole {
            return None;
        }
        let (above, module) = self.root.ancestors().skip(1).find_map(|a| Some((a, module_of(a)?)))?;
        let below = self.root.strip_prefix(above).ok()?.join(crate::index::bytes_path(dir));
        Some([module.as_bytes(), b"/", &crate::index::path_bytes(&below)].concat())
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
            Naming::Source => Package { name: declared.map(<[u8]>::to_vec), ..Package::default() },
            Naming::Directory => Package { dir: place, ..Package::default() },
            Naming::InitFiles => Package { name: self.dotted(dir), dir: place, declared: None },
            Naming::GoMod => {
                let mut name = self.import_path(dir);
                // Tests from outside are a package of their own, in the same directory.
                if path.ends_with(b"_test.go") && declared.is_some_and(|d| d.ends_with(b"_test")) {
                    name.iter_mut().for_each(|n| n.extend_from_slice(b"_test"));
                }
                Package { name, dir: place, declared: declared.map(<[u8]>::to_vec) }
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
}
