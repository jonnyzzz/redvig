//! Compares what the build uses with the files in `licenses/` (specs/distribution/licenses.md, § Which components):
//! each needs a file with its exact version, and what redvig ships must not be marked as a build tool only.

mod files;

use std::collections::{HashMap, HashSet};

use serde_json::Value;

const SHIPPED: [&str; 3] = ["bundled", "downloaded", "derived-source"];

/// Components that no file of the build names with a version. Their versions are checked by hand.
const BY_HAND: [(&str, &str, bool); 9] = [
    ("musl", "linked into the Linux binaries by toolchains_musl", true),
    ("llvm", "linked into the binaries by the Rust toolchain", true),
    ("mcp-steroid", "adapted in our code", true),
    ("shimmer", "the word weights of `redvig search`, embedded in the core", true),
    ("semble", "the rules for the order of `redvig search`, adapted in our code", true),
    ("kotlin", "the compiler of rules_kotlin", false),
    ("zulu-jdk", "the JDK of rules_java", false),
    ("zig", "the linker of hermetic_cc_toolchain for the macOS core", false),
    ("openssh", "the signing tool of tools/release/sign.py", false),
];

#[derive(Clone)]
struct Record {
    /// The file's name without `.cdx.json`.
    id: String,
    /// Without its version, such as `pkg:cargo/memchr`.
    purl: String,
    version: String,
    usages: Vec<String>,
}

struct Need {
    /// The purl without a version, or the id of the file.
    key: String,
    version: Version,
    user: String,
    shipped: bool,
}

#[derive(PartialEq)]
enum Version {
    Exact(String),
    /// A tag such as `v7` stands for every 7.x.y.
    Tag(String),
    ByHand,
}

impl Version {
    fn accepts(&self, version: &str) -> bool {
        match self {
            Version::Exact(v) => v == version,
            Version::Tag(v) => version == v || version.strip_prefix(v.as_str()).is_some_and(|rest| rest.starts_with('.')),
            Version::ByHand => true,
        }
    }
}

fn problems(needs: &[Need], records: &[Record]) -> Vec<String> {
    let mut problems = vec![];
    let mut used = HashSet::new();
    for need in needs {
        let what = match &need.version {
            Version::Exact(v) | Version::Tag(v) => format!("{} {v}", need.key),
            Version::ByHand => need.key.clone(),
        };
        let found: Vec<&Record> = records.iter().filter(|r| r.id == need.key || r.purl == need.key).collect();
        let Some(record) = found.iter().find(|r| need.version.accepts(&r.version)) else {
            let others: Vec<&str> = found.iter().map(|r| r.version.as_str()).collect();
            let why = if others.is_empty() { "has no file".into() } else { format!("has a file only for {}", others.join(", ")) };
            problems.push(format!("{what} ({}) {why} in licenses/", need.user));
            continue;
        };
        used.insert(&record.id);
        if need.shipped && !record.usages.iter().any(|u| SHIPPED.contains(&u.as_str())) {
            problems.push(format!("{what} ({}) is shipped, but licenses/{}.cdx.json says {}", need.user, record.id, record.usages.join(", ")));
        }
    }
    // //website:site_test covers the files of the website.
    for r in records.iter().filter(|r| !used.contains(&r.id) && r.usages != ["website"]) {
        problems.push(format!("licenses/{}.cdx.json: nothing in the build uses {} {}", r.id, r.id, r.version));
    }
    problems
}

/// The files of the build, by name.
struct Inputs(HashMap<String, String>);

impl Inputs {
    fn read() -> Self {
        let read = |p: std::path::PathBuf| {
            let text = std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
            (p.file_name().unwrap().to_str().unwrap().to_string(), text)
        };
        Inputs(files::data_files("INPUT_FILES").into_iter().map(read).collect())
    }

    fn text(&self, name: &str) -> &str {
        self.0.get(name).unwrap_or_else(|| panic!("no {name} in the inputs"))
    }

    /// The value of a line `NAME = "value"`; the wrappers have `name='value'` and `set "NAME=value"`.
    fn constant(&self, file: &str, name: &str) -> String {
        let value = self.text(file).lines().find_map(|l| {
            let l = l.trim().trim_start_matches("set \"");
            let value = l.strip_prefix(name)?.trim_start().strip_prefix('=')?;
            Some(value.trim().trim_matches(['"', '\'']).trim_start_matches('v').to_string())
        });
        value.unwrap_or_else(|| panic!("{file} does not set {name}"))
    }

    fn needs(&self) -> Vec<Need> {
        let mut needs = vec![];
        let mut add = |key: String, version, user: &str, shipped| needs.push(Need { key, version, user: user.into(), shipped });
        let exact = |v: &str| Version::Exact(v.to_string());

        for package in self.text("Cargo.lock").split("[[package]]").skip(1).filter(|p| p.contains("\nsource = ")) {
            add(format!("pkg:cargo/{}", quoted(package, "name")), exact(quoted(package, "version")), "cli/Cargo.lock", false);
        }
        for crate_ in self.text("linked_crates.txt").lines() {
            let at = crate_.match_indices('-').find(|(i, _)| crate_[i + 1..].starts_with(|c: char| c.is_ascii_digit())).unwrap().0;
            add(format!("pkg:cargo/{}", &crate_[..at]), exact(&crate_[at + 1..]), "linked into //cli:redvig", true);
        }

        for line in self.text("MODULE.bazel").lines().filter(|l| l.starts_with("bazel_dep(")) {
            add(quoted(line, "name").into(), exact(quoted(line, "version")), "MODULE.bazel", false);
        }
        for (file, name, id, shipped) in [
            // Its standard library is in the binaries.
            ("MODULE.bazel", "RUST_VERSION", "rust", true),
            ("MODULE.bazel", "RIPGREP", "ripgrep", false),
            ("MODULE.bazel", "INTELLIJ_BUILD", "intellij-platform", false),
            ("MODULE.bazel", "CYCLONEDX", "cyclonedx-schema", false),
            ("extensions.bzl", "HUGO_VERSION", "hugo", false),
            ("bazelw", "bazelisk_version", "bazelisk", false),
            ("bazelw.cmd", "BAZELISK_VERSION", "bazelisk", false),
        ] {
            add(id.into(), Version::Exact(self.constant(file, name)), file, shipped);
        }
        // Archives that a new line in MODULE.bazel downloads.
        for file in ["MODULE.bazel", "extensions.bzl"] {
            for host in ["https://github.com/", "https://raw.githubusercontent.com/"] {
                for url in self.text(file).split(host).skip(1) {
                    let repository: Vec<&str> = url.splitn(3, '/').take(2).collect();
                    add(format!("pkg:github/{}", repository.join("/")), Version::ByHand, file, false);
                }
            }
        }
        add("bazel".into(), exact(self.text(".bazelversion").trim()), ".bazelversion", false);
        let ide = self.text("ides.txt").lines().find_map(|l| l.strip_prefix("current ")).unwrap();
        add("intellij-idea".into(), exact(ide.split(' ').next().unwrap()), "intellij/smoke/ides.txt", false);
        self.maven(&mut add);

        for (name, text) in self.0.iter().filter(|(name, _)| name.ends_with(".yml") || name.ends_with(".yaml")) {
            for action in text.lines().filter_map(|l| l.trim().trim_start_matches("- ").strip_prefix("uses: ")) {
                let (repository, tag) = action.trim().split_once('@').expect("an action has a version");
                let tag = tag.split(' ').next().unwrap().trim_start_matches('v');
                add(format!("pkg:github/{repository}"), Version::Tag(tag.into()), &format!(".github/workflows/{name}"), false);
            }
        }
        for (id, user, shipped) in BY_HAND {
            add(id.into(), Version::ByHand, user, shipped);
        }
        needs
    }

    /// One file covers the IntelliJ Platform with the libraries under it: the plugin is compiled against them, the IDE
    /// provides them, and `//intellij:tests` checks that none is packaged.
    fn maven(&self, add: &mut impl FnMut(String, Version, &str, bool)) {
        let lock: Value = serde_json::from_str(self.text("maven_install.json")).unwrap();
        let artifacts = lock["artifacts"].as_object().unwrap();
        let mut platform = HashSet::new();
        let mut queue: Vec<&str> = artifacts.keys().map(String::as_str).filter(|k| k.starts_with("com.jetbrains.intellij.")).collect();
        while let Some(artifact) = queue.pop() {
            if platform.insert(artifact) {
                queue.extend(lock["dependencies"][artifact].as_array().into_iter().flatten().filter_map(Value::as_str));
            }
        }
        for (name, artifact) in artifacts {
            let version = Version::Exact(artifact["version"].as_str().unwrap().into());
            if name.starts_with("com.jetbrains.intellij.platform:") {
                add("intellij-platform".into(), version, "maven_install.json", false);
            } else if !platform.contains(name.as_str()) {
                add(format!("pkg:maven/{}", name.replace(':', "/")), version, "maven_install.json", false);
            }
        }
    }
}

/// The value of `name = "value"` in `text`.
fn quoted<'a>(text: &'a str, name: &str) -> &'a str {
    let from = text.find(&format!("{name} = \"")).unwrap_or_else(|| panic!("no {name} in {text}"));
    text[from..].split('"').nth(1).unwrap()
}

fn records() -> Vec<Record> {
    let read = |p: std::path::PathBuf| {
        let doc: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        let component = &doc["metadata"]["component"];
        let purl = component["purl"].as_str().unwrap_or_default();
        let usages = component["properties"].as_array().unwrap().iter().filter(|p| p["name"] == "redvig:usage");
        Record {
            id: p.file_name().unwrap().to_str().unwrap().trim_end_matches(".cdx.json").into(),
            purl: purl.split('@').next().unwrap().into(),
            version: component["version"].as_str().unwrap().into(),
            usages: usages.map(|p| p["value"].as_str().unwrap().into()).collect(),
        }
    };
    files::data_files("CDX_FILES").into_iter().map(read).collect()
}

#[test]
fn every_component_has_its_file() {
    let found = problems(&Inputs::read().needs(), &records());
    assert!(found.is_empty(), "see specs/distribution/licenses.md\n{}", found.join("\n"));
}

#[test]
fn the_table_lists_every_file() {
    let inputs = Inputs::read();
    for r in records() {
        assert!(inputs.text("README.md").contains(&format!("]({}.cdx.json)", r.id)), "licenses/README.md has no row for {}", r.id);
    }
}

/// The only problem after a change to the files.
fn after(change: impl Fn(&mut Vec<Record>)) -> String {
    let mut records = records();
    change(&mut records);
    let mut found = problems(&Inputs::read().needs(), &records);
    found.dedup();
    found.join("\n")
}

fn record<'a>(records: &'a mut [Record], id: &str) -> &'a mut Record {
    records.iter_mut().find(|r| r.id == id).unwrap()
}

#[test]
fn a_missing_file_is_found() {
    for (id, user) in [
        ("hugo", "extensions.bzl"),
        ("checkout", "release.yml"),
        ("platforms", "MODULE.bazel"),
        ("junit", "maven_install.json"),
        ("musl", "linked into the Linux binaries"),
        ("ed25519-dalek", "linked into //cli:redvig"),
    ] {
        let found = after(|r| r.retain(|r| r.id != id));
        assert!(found.contains(user) && found.contains(id) && found.contains("has no file"), "{id}: {found}");
    }
}

#[test]
fn an_outdated_version_is_found() {
    for id in ["memchr", "rust", "upload-artifact", "setup-bazel", "intellij-platform", "bazel", "bazelisk"] {
        let found = after(|r| record(r, id).version = "0.0.1".into());
        assert!(found.contains("has a file only for 0.0.1"), "{id}: {found}");
    }
}

#[test]
fn a_shipped_component_marked_as_a_build_tool_is_found() {
    for id in ["memchr", "rust", "musl"] {
        let found = after(|r| record(r, id).usages = vec!["build-tool".into()]);
        assert!(found.contains("is shipped, but") && found.contains(id), "{id}: {found}");
    }
}

#[test]
fn a_file_that_nothing_uses_is_found() {
    let found = after(|r| {
        let old = Record { version: "0.0.1".into(), id: "memchr-0".into(), ..record(r, "memchr").clone() };
        r.push(old);
    });
    assert_eq!(found, "licenses/memchr-0.cdx.json: nothing in the build uses memchr-0 0.0.1");
}
