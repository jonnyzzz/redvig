//! `outline`, `symbols`, `def`, `refs`, and `package` on real trees (specs/cli/symbols.md): the same
//! answers with and without the index, after any change on the disk, and over MCP.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

use serde_json::{Value, json};

fn redvig() -> PathBuf {
    let Ok(p) = std::env::var("REDVIG_BIN") else {
        return option_env!("CARGO_BIN_EXE_redvig").expect("the redvig binary").into();
    };
    let r = runfiles::Runfiles::create().expect("runfiles");
    r.rlocation_from(&p, option_env!("REPOSITORY_NAME").expect("REPOSITORY_NAME")).expect("a runfile")
}

/// A repository and a home directory, deleted at the end.
struct Repo {
    base: PathBuf,
    root: PathBuf,
}

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

const SHOP: &str = "\
package shop;

import shop.model.Item;
import shop.store.*;

public class Shop implements Closeable {
    private int count;
    public void sell(Item item) {
        int size = item.size();
        audit(size, count);
        Store store = open(item);
        Hidden hidden = null;
    }
    void audit(int size, int count) {}
    public void close() {}
}
";

impl Repo {
    fn new(name: &str) -> Repo {
        let base = std::env::temp_dir().join(format!("redvig-symbols-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("home")).unwrap();
        fs::create_dir_all(base.join("repo/.git")).unwrap();
        let base = if cfg!(windows) { base } else { fs::canonicalize(base).unwrap() };
        let repo = Repo { root: base.join("repo"), base };
        repo.write(".gitignore", "/out/\n");
        repo.write("README.md", "class Shop {}\n");
        repo.write("java/shop/Shop.java", SHOP);
        repo.write("java/shop/Closeable.java", "package shop;\ninterface Closeable { void close(); }\n");
        repo.write("java/shop/model/Item.java", "package shop.model;\npublic class Item {\n    public int size() { return 1; }\n}\n");
        repo.write("java/shop/store/Store.java", "package shop.store;\npublic interface Store { Store open(shop.model.Item item); }\n");
        repo.write("java/other/Store.java", "package other;\nclass Store { private void audit() {} }\n");
        repo.write("java/other/Item.java", "package other;\nclass Item { private static class Hidden {} }\n");
        repo.write("c/include/shop/list.h", "#define LIST 1\nstruct list { int size; };\nint list_add(struct list *l);\nstatic inline int list_one(void) { return 1; }\n");
        repo.write("c/lib/list.c", "#include <shop/list.h>\nint list_add(struct list *l)\n{\n\treturn l->size++;\n}\nstatic int helper(void) { return 0; }\n");
        repo.write("c/main.c", "#include <shop/list.h>\n#include \"lib/extra.h\"\nint main(void)\n{\n\tstruct list l = { .size = LIST };\n\thelper();\n\treturn list_add(&l) + list_one() + extra();\n}\n");
        repo.write("c/lib/extra.h", "int extra(void);\n");
        repo.write("out/Generated.java", "class Generated { Shop shop; }\n");
        repo
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn command(&self, dir: &str) -> Command {
        let mut c = Command::new(redvig());
        let home = self.base.join("home");
        c.current_dir(self.root.join(dir)).env("HOME", &home).env("USERPROFILE", &home);
        c.env_remove("XDG_CONFIG_HOME").env_remove("REDVIG_NO_INDEX").stdin(Stdio::null());
        c
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command("").args(args).output().unwrap()
    }

    fn ok(&self, args: &[&str]) -> String {
        let o = self.run(args);
        assert!(o.status.success(), "{args:?}: {o:?}");
        String::from_utf8(o.stdout).unwrap()
    }

    /// Checks that the index and the disk give the same, and returns it.
    fn same(&self, args: &[&str]) -> String {
        let index = self.run(args);
        let disk = self.command("").env("REDVIG_NO_INDEX", "1").args(args).output().unwrap();
        let text = |o: &Output| format!("{:?}\n{}{}", o.status.code(), String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        assert_eq!(text(&index), text(&disk), "{args:?}");
        String::from_utf8(index.stdout).unwrap()
    }

    /// Asks everything, and returns the declarations.
    fn all_same(&self) -> String {
        for args in [&["refs", "Item"][..], &["refs", "size"], &["refs", "Shop"], &["def", "Store"], &["def", "list_add"], &["package"], &["package", "shop"], &["package", "c/lib"]] {
            self.same(args);
        }
        self.same(&["symbols", ""])
    }

    fn store(&self) -> PathBuf {
        fs::read_dir(self.base.join("home/.redvig/index")).unwrap().next().unwrap().unwrap().path()
    }

    fn symbol_files(&self) -> Vec<PathBuf> {
        let all = fs::read_dir(self.store()).unwrap().map(|e| e.unwrap().path());
        all.filter(|p| p.extension().is_some_and(|e| e == "symbols")).collect()
    }

    /// `FILE:LINE:COL` of the last place where a line has `text`.
    fn place(&self, file: &str, text: &str) -> String {
        let source = fs::read_to_string(self.root.join(file)).unwrap();
        let (line, column) = source.lines().enumerate().filter_map(|(i, l)| Some((i + 1, l.find(text)? + 1))).last().unwrap();
        format!("{file}:{line}:{column}")
    }
}

#[test]
fn outline_shows_the_declarations_of_a_file() {
    let repo = Repo::new("outline");
    let expected = "\
package shop
6-16: public class Shop implements Closeable
7:   private int count;
8-13:   public void sell(Item item)
14:   void audit(int size, int count)
15:   public void close()
";
    assert_eq!(repo.same(&["outline", "java/shop/Shop.java"]), expected);
    // One file needs no index.
    assert!(!repo.base.join("home/.redvig").exists());
    // An ignored file and one with errors work too; the latter says that something can be missing.
    assert_eq!(repo.ok(&["outline", "out/Generated.java"]), "1: class Generated\n1:   Shop shop;\n");
    repo.write("Bad.java", "class Bad {\n    int good;\n    void broken( {\n}\nclass Next { }\n");
    let bad = repo.run(&["outline", "Bad.java"]);
    let text = String::from_utf8(bad.stdout).unwrap();
    assert!(text.contains("int good;") && String::from_utf8_lossy(&bad.stderr).contains("can be missing"), "{text}");
    for (args, code) in [(&["outline", "README.md"][..], 2), (&["outline", "absent.c"], 2), (&["outline"], 2), (&["outline", "--deep", "c/main.c"], 2)] {
        assert_eq!(repo.run(args).status.code(), Some(code), "{args:?}");
    }
}

#[test]
fn symbols_finds_declarations() {
    let repo = Repo::new("symbols");
    let all = repo.same(&["symbols", "^Store$"]);
    let expected = "\
java/other/Store.java:2: class other.Store: class Store
java/shop/store/Store.java:2: interface shop.store.Store: public interface Store
";
    assert_eq!(all, expected);
    let one = "java/shop/store/Store.java:2: interface shop.store.Store: public interface Store\n";
    for args in [
        &["symbols", "-k", "interface,enum", "Store"][..],
        &["symbols", "-p", "shop.store", "^Store$"],
        &["symbols", "-p", "shop", "^Store$"],
        &["symbols", "^Store$", "java/shop"],
        &["symbols", "-i", "^store$", "java/shop/store/Store.java"],
    ] {
        assert_eq!(repo.same(args), one, "{args:?}");
    }
    assert_eq!(repo.same(&["symbols", "-t", "c", "^(size|list)$"]).lines().count(), 2);
    assert_eq!(repo.same(&["symbols", "-p", "c/lib", "."]).lines().count(), 3);
    // Nothing from an ignored file, and nothing for a part of a package name.
    for args in [&["symbols", "Generated"][..], &["symbols", "-p", "sho", "."], &["symbols", "^size$", "java/other"]] {
        repo.same(args);
        assert_eq!(repo.run(args).status.code(), Some(1), "{args:?}");
    }
    for args in [&["symbols", "("][..], &["symbols", "-k", "thing", "x"], &["symbols", "-t", "cobol", "x"], &["symbols", "x", "absent"], &["symbols"]] {
        assert_eq!(repo.run(args).status.code(), Some(2), "{args:?}");
    }
    // From a directory below, for the whole repository, with paths that work there.
    let below = repo.command("java/shop").args(["symbols", "^Store$"]).output().unwrap();
    let below = String::from_utf8(below.stdout).unwrap();
    assert_eq!(below, all.replace("java/other", "../other").replace("java/shop/", ""));
}

/// The names of an answer of `symbols`.
fn names(answer: &str) -> Vec<&str> {
    answer.lines().map(|l| l.splitn(4, ": ").nth(1).unwrap().split(' ').nth(1).unwrap()).collect()
}

#[test]
fn names_by_pattern() {
    let repo = Repo::new("patterns");
    repo.write("java/shop/UserProvider.java", "package shop;\nclass UserProvider { UserProviders all; void getUserById() { getUserById(); } }\nclass UserProviders { }\n");
    for (args, expected) in [
        (&["--glob", "*Provider"][..], &["shop.UserProvider"][..]),
        (&["--glob", "User*", "java"], &["shop.UserProvider", "shop.UserProviders"]),
        (&["--glob", "shop.**.Store"], &["shop.store.Store"]),
        (&["--glob", "shop.*.*"], &["shop.Shop.count", "shop.Shop.sell", "shop.Shop.audit", "shop.Shop.close", "shop.Closeable.close", "shop.UserProvider.all", "shop.UserProvider.getUserById", "shop.model.Item", "shop.store.Store"]),
        (&["--glob", "-i", "-k", "class", "*STORE"], &["other.Store"]),
        (&["--glob", "list.s?ze"], &["list.size"]),
        (&["--camel", "UsProv"], &["shop.UserProvider", "shop.UserProviders"]),
        (&["--camel", "gUBI"], &["shop.UserProvider.getUserById"]),
        (&["--camel", "lO"], &["list_one"]),
        (&["--qualified", r"^shop\.(model|store)\.\w+$"], &["shop.model.Item", "shop.store.Store"]),
        (&["--qualified", "-i", "-t", "java", "SHOP.*close$"], &["shop.Closeable.close", "shop.Shop.close"]),
        (&["-e", "^aud", "java/other"], &["other.Store.audit"]),
    ] {
        let answer = repo.same(&[&["symbols"], args].concat());
        let (mut found, mut expected) = (names(&answer), expected.to_vec());
        found.sort_unstable();
        expected.sort_unstable();
        assert_eq!(found, expected, "{args:?}");
    }

    let found = repo.same(&["refs", "--glob", "User*"]);
    assert_eq!(found.lines().count(), 2, "{found}");
    assert!(found.contains(": type UserProviders in UserProvider.all: "), "{found}");
    assert!(found.starts_with("1 use of 1 name that matches User*; "), "{found}");
    // One name by a pattern has the uses of that name.
    let places = |a: String| a.lines().skip(1).map(|l| l.split(": ").next().unwrap().to_string()).collect::<Vec<_>>();
    for pattern in [&["-e", "^Item$"][..], &["--glob", "Item"], &["-e", "-i", "^ITEM$"]] {
        assert_eq!(places(repo.same(&[&["refs"], pattern].concat())), places(repo.same(&["refs", "Item"])), "{pattern:?}");
    }
    assert_eq!(repo.same(&["refs", "-p", "shop.store", "Item"]).lines().count(), 2);
    assert_eq!(repo.same(&["refs", "-t", "c", "-e", "."]).lines().filter(|l| l.contains("java")).count(), 0);

    assert_eq!(repo.same(&["package", "--glob", "shop.**"]), "shop.model: 1 file\nshop.store: 1 file\n");
    assert_eq!(repo.same(&["package", "-e", "^c/"]), "c/include/shop: 1 file\nc/lib: 2 files\n");
    assert_eq!(repo.same(&["package", "-t", "c", "--glob", "*"]), "c: 1 file\n");

    for (args, code) in [
        (&["symbols", "--glob", "a[b]"][..], 2),
        (&["symbols", "-g", "*x"], 2),
        (&["symbols", "--camel", "-i", "UP"], 2),
        (&["symbols", "--glob", "Provider"], 1),
        (&["refs", "--glob", "shop.Item"], 2),
        (&["refs", "-i", "Item"], 2),
        (&["package", "-e"], 2),
        (&["package", "--glob", "nothing"], 1),
    ] {
        repo.same(args);
        assert_eq!(repo.run(args).status.code(), Some(code), "{args:?}");
    }
}

#[test]
fn def_ranks_the_candidates() {
    let repo = Repo::new("def");
    let shop = "java/shop/Shop.java";
    let def = |file: &str, text: &str| {
        let out = repo.same(&["def", &repo.place(file, text)]);
        let tag = |l: &str| format!("{} {}", l.split(':').next().unwrap(), &l[l.rfind('[').unwrap_or(0)..]);
        (out.lines().next().unwrap().to_string(), out.lines().skip(1).map(tag).collect::<Vec<_>>())
    };
    assert_eq!(def(shop, "Item;").1, ["java/shop/model/Item.java [imported]", "java/other/Item.java [elsewhere]"]);
    let (head, stores) = def(shop, "Store store");
    assert_eq!(head, "2 candidates by the name Store, the nearest first");
    assert_eq!(stores, ["java/shop/store/Store.java [wildcard import]", "java/other/Store.java [elsewhere]"]);
    assert_eq!(def(shop, "Closeable").1, ["java/shop/Closeable.java [same package]"]);
    // A call goes to the method; the private one of another class comes last.
    assert_eq!(def(shop, "audit(size").1, ["java/shop/Shop.java [same file]", "java/other/Store.java [private there]"]);
    assert_eq!(def(shop, "Hidden hidden").1, ["java/other/Item.java [private there]"]);
    // One candidate is still no more than a candidate.
    assert_eq!(def(shop, "Hidden hidden").0, "1 candidate by the name Hidden");
    let local = repo.same(&["def", &repo.place(shop, "size, count)")]);
    assert_eq!(local, "java/shop/Shop.java:9: local variable or parameter size, used up to line 13: int size = item.size();\n");

    // C: the header that is included, and then the definition; what is static elsewhere comes last.
    assert_eq!(def("c/main.c", "list_add").1, ["c/lib/list.c [imported]", "c/include/shop/list.h [imported]"]);
    assert_eq!(def("c/main.c", "list_one").1, ["c/include/shop/list.h [imported]"]);
    assert_eq!(def("c/main.c", "extra()").1, ["c/lib/extra.h [imported]"]);
    assert_eq!(def("c/main.c", "helper").1, ["c/lib/list.c [private there]"]);
    assert_eq!(def("c/main.c", "size =").1, ["c/include/shop/list.h [imported]"]);

    // By name: all, also qualified. By the line that an answer shows.
    assert_eq!(repo.same(&["def", "Store"]).lines().count(), 3);
    for name in ["open", "Store.open", "shop.store.Store.open"] {
        assert!(repo.same(&["def", name]).ends_with("java/shop/store/Store.java:2: method shop.store.Store.open: Store open(shop.model.Item item);\n"));
    }
    assert!(repo.same(&["def", "list_add"]).lines().nth(1).unwrap().starts_with("c/lib/list.c:2: function list_add: int list_add("));
    assert!(repo.same(&["def", "java/shop/Shop.java:6"]).contains("[same file]"));
    for (args, code) in [
        (&["def", "Absent"][..], 1),
        (&["def", "other.Store.open"], 1),
        (&["def", "java/shop/Shop.java:1:1"], 2),
        (&["def", "java/shop/Shop.java:99:1"], 2),
        (&["def", "java/shop/Shop.java:5"], 2),
        (&["def", "java/shop/Shop.java"], 2),
        (&["def", "Absent.java:1:1"], 2),
        (&["def"], 2),
    ] {
        repo.same(args);
        assert_eq!(repo.run(args).status.code(), Some(code), "{args:?}");
    }
}

/// How `def` finds the target of an import in the languages that import directories or modules.
#[test]
fn def_follows_the_imports_of_each_language() {
    let repo = Repo::new("imports");
    repo.write("go/pkg/store/store.go", "package store\n\ntype Base struct{ size int }\n\nfunc Open() *Base { return nil }\nfunc (b *Base) Close() {}\nfunc helper() {}\n");
    repo.write("go/other/store.go", "package other\n\nfunc Open() {}\nfunc helper() {}\nfunc (o Other) Close() {}\n");
    repo.write("go/shop/shop.go", "package shop\n\nimport (\n\ts \"example.org/go/pkg/store\"\n\t\"errors\"\n)\n\nfunc Sell() {\n\ts.Open().Close()\n\terrors.New()\n\thelper()\n\tlater()\n}\n");
    repo.write("go/lib/errors/errors.go", "package errors\n\nfunc New() {}\n");
    repo.write("go/shop/later.go", "package shop\n\nfunc later() {}\n");
    repo.write("py/shop/__init__.py", "from .model import Item\nfrom ..base import Base\nfrom lib.tools import tool\nfrom os import getcwd\n\nitem = Item(Base, tool(), getcwd())\n");
    repo.write("py/shop/model.py", "class Item: pass\n");
    repo.write("py/base.py", "class Base: pass\n");
    repo.write("py/src/lib/tools.py", "def tool(): pass\n");
    repo.write("py/fake/os.py", "def getcwd(): pass\n");
    repo.write("py/src/other/tools.py", "def tool(): pass\nclass Item: pass\n");
    repo.write("js/src/main.js", "import { open } from './shop/index.js';\nimport { close } from '../lib';\nimport { useState } from 'react';\n\nopen(close(useState));\nnew Till().ring();\n");
    repo.write("js/src/shop/index.js", "export function open() {}\n");
    repo.write("js/lib/index.js", "export const close = () => 1;\n");
    repo.write("js/src/react.js", "function useState() {}\nfunction open() {}\n");
    repo.write("js/src/till.js", "class Till { ring() { this.#bell(); } #bell() {} }\nTill.prototype.stop = function () {};\n");
    let def = |file: &str, text: &str| {
        let out = repo.same(&["def", &repo.place(file, text)]);
        out.lines().skip(1).map(|l| format!("{} {}", l.split(':').next().unwrap(), &l[l.rfind('[').unwrap()..])).collect::<Vec<_>>()
    };
    let shop = "go/shop/shop.go";
    assert_eq!(def(shop, "Open()"), ["go/pkg/store/store.go [imported]", "go/other/store.go [elsewhere]"]);
    assert_eq!(def(shop, "Close()"), ["go/pkg/store/store.go [imported]", "go/other/store.go [elsewhere]"]);
    assert_eq!(def(shop, "helper()"), ["go/other/store.go [private there]", "go/pkg/store/store.go [private there]"]);
    // The standard library is not here, and a directory of the same name is not it.
    assert_eq!(def(shop, "New()"), ["go/lib/errors/errors.go [elsewhere]"]);
    assert_eq!(def(shop, "later()"), ["go/shop/later.go [same package]"]);
    let init = "py/shop/__init__.py";
    assert_eq!(def(init, "Item("), ["py/shop/model.py [imported]", "py/src/other/tools.py [elsewhere]"]);
    assert_eq!(def(init, "Base,"), ["py/base.py [imported]"]);
    assert_eq!(def(init, "tool()"), ["py/src/lib/tools.py [imported]", "py/src/other/tools.py [elsewhere]"]);
    assert_eq!(def(init, "getcwd()"), ["py/fake/os.py [elsewhere]"]);
    let main = "js/src/main.js";
    assert_eq!(def(main, "open(close"), ["js/src/shop/index.js [imported]", "js/src/react.js [same package]"]);
    assert_eq!(def(main, "close(use"), ["js/lib/index.js [imported]"]);
    // `react` alone is a package from elsewhere, and no file here.
    assert_eq!(def(main, "useState))"), ["js/src/react.js [same package]"]);

    // TypeScript names the file that is made from `shop.ts`, and uses JavaScript.
    repo.write("ts/app.tsx", "import { Shop } from './shop.js';\nimport { price } from './old';\nimport type { Tax } from './types';\n\nconst tax: Tax = price(new Shop());\n");
    repo.write("ts/shop.ts", "export class Shop { constructor(private till: number) {} }\n");
    repo.write("ts/old.js", "export function price() {}\n");
    repo.write("ts/types.d.ts", "export type Tax = number;\n");
    repo.write("ts/other/shop.ts", "export class Shop {}\nexport type Tax = 1;\nfunction price() {}\n");
    let app = "ts/app.tsx";
    assert_eq!(def(app, "Shop()"), ["ts/shop.ts [imported]", "ts/other/shop.ts [elsewhere]"]);
    assert_eq!(def(app, "price(new"), ["ts/old.js [imported]", "ts/other/shop.ts [elsewhere]"]);
    assert_eq!(def(app, "Tax ="), ["ts/types.d.ts [imported]", "ts/other/shop.ts [elsewhere]"]);
    assert_eq!(names(&repo.same(&["symbols", "-t", "typescript", "^(till|tax)$"])), ["tax", "Shop.till"]);

    // A `.h` with a class is C++, and C++ uses the functions of C.
    repo.write("cpp/include/till/till.h", "#pragma once\nnamespace till {\nclass Till {\n public:\n  void ring(int times);\n  int size;\n};\n}\n");
    repo.write("cpp/include/till/bell.h", "int bell_ring(int times);\n");
    repo.write("cpp/src/till.cc", "#include \"till/till.h\"\nnamespace till {\nvoid Till::ring(int times) {}\n}\n");
    repo.write("cpp/src/bell.c", "#include <till/bell.h>\nint bell_ring(int times) { return times; }\n");
    repo.write("cpp/src/main.cpp", "#include <till/till.h>\n#include <till/bell.h>\nint main() {\n  till::Till t;\n  t.ring(t.size + bell_ring(2));\n}\n");
    repo.write("cpp/other/ring.h", "void ring(void);\nint size;\n");
    let main = "cpp/src/main.cpp";
    // The definition before the declaration, and no function: it is called with `t.`.
    assert_eq!(def(main, "ring(t"), ["cpp/src/till.cc [imported]", "cpp/include/till/till.h [imported]"]);
    assert_eq!(def(main, "size +"), ["cpp/include/till/till.h [imported]", "c/include/shop/list.h [elsewhere]"]);
    assert_eq!(def(main, "bell_ring"), ["cpp/src/bell.c [imported]", "cpp/include/till/bell.h [imported]"]);
    assert_eq!(names(&repo.same(&["symbols", "-t", "cpp", "^(ring|size)$"])), ["till.Till.ring", "till.Till.size", "Till.ring"]);
    assert_eq!(names(&repo.same(&["symbols", "-t", "c", "^(ring|size)$"])), ["list.size", "ring", "size"]);

    repo.write("rs/app/src/main.rs", "use crate::shop::Shop;\nuse big_store::disk::{self, save};\nuse crate::Root;\nuse std::disk::load;\nmod shop;\nstruct Root;\nfn main() { Shop::open(save(Root)); load() }\n");
    repo.write("rs/app/src/shop/mod.rs", "use super::Root;\nuse self::inner::deep;\nmod inner;\npub struct Shop;\nimpl Shop { pub fn open(_: Root) { deep() } }\n");
    repo.write("rs/app/src/shop/inner.rs", "use super::Shop;\npub fn deep() -> Shop { Shop }\n");
    repo.write("rs/warehouse/src/disk.rs", "pub fn save() {}\npub fn load() {}\npub struct Shop;\n");
    repo.write("rs/warehouse/src/lib.rs", "pub mod disk;\npub struct Root;\nfn save() {}\nfn deep() {}\n");
    repo.write("rs/app/Cargo.toml", "[package]\nname = \"app\"\n");
    // The directory has another name than the crate.
    repo.write("rs/warehouse/Cargo.toml", "[package]\nname = \"big-store\"\n");
    let main = "rs/app/src/main.rs";
    // `disk` is imported, and with it all that is in it.
    assert_eq!(def(main, "Shop::open"), ["rs/app/src/shop/mod.rs [imported]", "rs/warehouse/src/disk.rs [imported]"]);
    assert_eq!(def(main, "save(Root)"), ["rs/warehouse/src/disk.rs [imported]", "rs/warehouse/src/lib.rs [elsewhere]"]);
    assert_eq!(def(main, "load() }"), ["rs/warehouse/src/disk.rs [imported]"]);
    assert_eq!(def("rs/app/src/shop/inner.rs", "Shop {"), ["rs/app/src/shop/mod.rs [imported]", "rs/warehouse/src/disk.rs [elsewhere]"]);
    assert_eq!(def("rs/app/src/shop/mod.rs", "deep() }"), ["rs/app/src/shop/inner.rs [imported]", "rs/warehouse/src/lib.rs [elsewhere]"]);
    assert_eq!(def("rs/app/src/shop/mod.rs", "Root) {"), ["rs/app/src/main.rs [imported]", "rs/warehouse/src/lib.rs [elsewhere]"]);
    assert_eq!(names(&repo.same(&["symbols", "-t", "rust", "^open$"])), ["Shop.open"]);

    // A member that is declared outside of its type.
    assert_eq!(names(&repo.same(&["symbols", "-t", "go", "--glob", "*.Close"])), ["Other.Close", "Base.Close"]);
    assert!(repo.same(&["def", "Base.Close"]).ends_with("go/pkg/store/store.go:6: method Base.Close: func (b *Base) Close()\n"));
    assert!(repo.same(&["def", "Till.stop"]).contains("js/src/till.js:2: method Till.stop"));
    // The `#` of a private member is a part of its name.
    for name in ["#bell", "Till.#bell"] {
        assert!(repo.same(&["def", name]).contains("js/src/till.js:1: method Till.#bell"), "{name}");
    }
    assert_eq!(repo.same(&["refs", "#bell"]).lines().count(), 2);
    assert_eq!(repo.same(&["package", "-t", "go"]), "go/lib/errors: 1 file\ngo/other: 1 file\ngo/pkg/store: 1 file\ngo/shop: 2 files\n");
}

#[test]
fn refs_and_packages() {
    let repo = Repo::new("refs");
    let expected = "\
3 uses of the name Item; 2 declarations have it, and the syntax does not tell which one is used
java/shop/Shop.java:3: import: import shop.model.Item;
java/shop/Shop.java:8: type in Shop.sell: public void sell(Item item) {
java/shop/store/Store.java:2: type in Store.open: public interface Store { Store open(shop.model.Item item); }
";
    assert_eq!(repo.same(&["refs", "Item"]), expected);
    assert_eq!(repo.same(&["refs", "-k", "call", "audit"]).lines().count(), 2);
    assert_eq!(repo.run(&["refs", "-k", "inherit", "audit"]).status.code(), Some(1));
    // The local variables called `size` and `count` are no uses of the field and the method.
    let size = repo.same(&["refs", "size", "java"]);
    assert_eq!(size.lines().skip(1).collect::<Vec<_>>(), ["java/shop/Shop.java:9: call in Shop.sell: int size = item.size();"]);
    assert_eq!(repo.same(&["refs", &repo.place("java/shop/model/Item.java", "size")]).lines().count(), 4);
    assert!(repo.same(&["refs", &repo.place("java/shop/Shop.java", "item)")]).contains("local variable or parameter item"));
    assert_eq!(repo.run(&["refs", "main"]).status.code(), Some(1));
    assert_eq!(repo.run(&["refs", "Item.size"]).status.code(), Some(2));

    let all = "c: 1 file\nc/include/shop: 1 file\nc/lib: 2 files\nother: 2 files\nshop: 2 files\nshop.model: 1 file\nshop.store: 1 file\n";
    assert_eq!(repo.same(&["package"]), all);
    let shop = "\
shop: 2 files
java/shop/Closeable.java: 2 declarations
java/shop/Shop.java: 5 declarations
imports shop.model in 1 file
imports shop.store in 1 file
";
    assert_eq!(repo.same(&["package", "shop"]), shop);
    assert!(repo.same(&["package", "c/"]).ends_with("imports lib/extra.h in 1 file\nimports shop/list.h in 1 file\n"));
    assert_eq!(repo.run(&["package", "sho"]).status.code(), Some(1));
}

/// The wildcard import once took the use of the import before it.
#[test]
fn an_import_before_a_wildcard_is_a_use() {
    let repo = Repo::new("wildcard");
    let mut missed = Vec::new();
    for (path, text) in [
        ("py/a.py", "from . import store\nfrom ..base import *\n"),
        ("py/b.py", "import store\nfrom base import *\n"),
        ("java/A.java", "import shop.store;\nimport base.*;\n"),
        ("java/B.java", "import static shop.Util.store;\nimport static base.Util.*;\n"),
        ("rust/a.rs", "use shop::store;\nuse super::*;\n"),
        ("rust/b.rs", "use shop::{store, base::*};\n"),
        ("js/a.js", "import store from './shop';\nexport * from './base';\n"),
        ("js/b.js", "import { store } from './shop';\nimport * as base from './base';\n"),
        ("ts/a.ts", "import { type store } from './shop';\nexport * from './base';\n"),
        ("ts/b.tsx", "import store from './shop';\nimport * as base from './base';\n"),
    ] {
        repo.write(path, text);
        let answer = repo.same(&["refs", "store", path]);
        if !answer.lines().any(|l| l.starts_with(&format!("{path}:1"))) {
            missed.push((path, answer));
        }
    }
    assert!(missed.is_empty(), "{missed:?}");
}

#[test]
fn answers_follow_the_disk() {
    let repo = Repo::new("changes");
    repo.all_same();
    let (shop, has) = (repo.root.join("java/shop/Shop.java"), |name: &str| repo.all_same().contains(name));
    // An edit, also one of the same length.
    repo.write("java/shop/Shop.java", &SHOP.replace("void sell", "void give"));
    assert!(has("Shop.give") && !has("Shop.sell"));
    // Syntax errors in the middle of an edit, and their end.
    repo.write("java/shop/Shop.java", &SHOP.replace("void sell(Item item) {", "void sell(Item item {{"));
    assert!(has("shop.Shop"));
    repo.write("java/shop/Shop.java", SHOP);
    assert!(has("Shop.sell"));
    // New files, in a new directory too; a new kind of file; a rename; a deletion.
    repo.write("java/shop/New.java", "package shop; class New { Shop shop; }");
    repo.write("fresh/deep/Fresh.java", "package fresh; class Fresh { Item item; }");
    assert!(has("shop.New") && has("fresh.Fresh"));
    fs::rename(repo.root.join("README.md"), repo.root.join("Readme.java")).unwrap();
    assert!(has("Readme.java:1: class Shop"));
    fs::rename(repo.root.join("java/other"), repo.root.join("java/moved")).unwrap();
    assert!(has("java/moved/Store.java") && !has("java/other/"));
    fs::remove_file(&shop).unwrap();
    assert!(!has("java/shop/Shop.java"));
    fs::remove_dir_all(repo.root.join("c")).unwrap();
    assert!(!has("list_add"));
    // Ignore rules.
    repo.write(".gitignore", "/fresh/\n");
    assert!(has("Generated") && !has("fresh.Fresh"));
    // Too large for symbols, and no text. The answer says so when it finds nothing.
    repo.write("java/Large.java", &format!("class Large {{}} /*{}*/", "x".repeat(2 << 20)));
    repo.write("java/Binary.java", "class Binary {}\0");
    assert!(!has("Large") && !has("Binary"));
    let nothing = repo.run(&["symbols", "Large"]);
    assert!(String::from_utf8_lossy(&nothing.stderr).contains("2 files have no symbols"), "{nothing:?}");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("New.java", repo.root.join("java/shop/Link.java")).unwrap();
        assert!(!has("Link.java"));
    }
    // So many changes that the index is written anew.
    for i in 0..300 {
        repo.write(&format!("many/M{i}.java"), &format!("package many; class M{i} {{ Item item; }}"));
    }
    assert!(has("many.M299") && has("shop.New"));
    assert_eq!(repo.symbol_files().len(), 1, "the files of the old index are gone");
}

/// Only a symbol query pays for symbols.
#[test]
fn a_text_search_builds_no_symbols() {
    let repo = Repo::new("lazy");
    repo.ok(&["rg", "Shop"]);
    repo.ok(&["index"]);
    assert_eq!(repo.symbol_files().len(), 0);
    assert!(repo.ok(&["index", "status"]).contains("symbols      0 of 1 shards"));
    repo.ok(&["symbols", "Shop"]);
    assert_eq!(repo.symbol_files().len(), 1);
    assert!(repo.ok(&["index", "status"]).contains("symbols      1 of 1 shards"));
    assert_eq!(repo.ok(&["index", "clear"]), "deleted\n");
    assert_eq!(repo.symbol_files().len(), 0);
    assert!(repo.all_same().contains("shop.Shop"));
}

#[test]
fn damaged_symbols_are_built_again() {
    let repo = Repo::new("damaged");
    let expected = repo.all_same();
    let good = fs::read(&repo.symbol_files()[0]).unwrap();
    let records = 64..good.len();
    let mut cases = vec![b"junk".to_vec(), vec![], good[..good.len() / 2].to_vec(), vec![0xff; good.len()]];
    // Of another version of redvig.
    cases.push(good.iter().enumerate().map(|(i, b)| if i == 9 { !b } else { *b }).collect());
    // The right size, but the records point anywhere.
    for value in [0xff, 0x7f] {
        cases.push(good.iter().enumerate().map(|(i, b)| if records.contains(&i) { value } else { *b }).collect());
    }
    for (i, bad) in cases.iter().enumerate() {
        fs::write(&repo.symbol_files()[0], bad).unwrap();
        assert_eq!(repo.ok(&["symbols", ""]), expected, "case {i}");
        assert!(fs::read(&repo.symbol_files()[0]).unwrap() == good, "case {i}");
    }
    // Damage in any one place never crashes a command or keeps it from ending.
    for at in (64..good.len()).step_by(good.len() / 60) {
        let mut bad = good.clone();
        bad[at] = 0xff;
        fs::write(&repo.symbol_files()[0], &bad).unwrap();
        for args in [&["symbols", ""][..], &["refs", "Item"], &["package"]] {
            let code = repo.run(args).status.code();
            assert!(matches!(code, Some(0 | 1)), "byte {at}: {args:?}: {code:?}");
        }
        fs::remove_file(&repo.symbol_files()[0]).unwrap();
        repo.ok(&["symbols", ""]);
    }
}

#[test]
fn many_processes_share_the_symbols() {
    let repo = Repo::new("parallel");
    for i in 0..400 {
        repo.write(&format!("many/M{i}.java"), &format!("package many; class M{i} {{ Item item; }}"));
    }
    let expected = repo.command("").env("REDVIG_NO_INDEX", "1").args(["refs", "Item"]).output().unwrap().stdout;
    std::thread::scope(|s| {
        for n in 0..8 {
            let (repo, expected) = (&repo, &expected);
            s.spawn(move || {
                for i in 0..4 {
                    if n == 0 {
                        // Renews the index under the others.
                        (0..300).for_each(|k| repo.write(&format!("texts/{i}/{k}.txt"), "x"));
                    }
                    assert_eq!(&repo.run(&["refs", "Item"]).stdout, expected);
                }
            });
        }
    });
}

/// A tree that is in no repository is read from the disk.
#[test]
fn a_tree_without_git() {
    let repo = Repo::new("plain");
    fs::remove_dir_all(repo.root.join(".git")).unwrap();
    assert!(repo.same(&["symbols", "^Shop$"]).contains("java/shop/Shop.java:6: class shop.Shop"));
    assert!(!repo.base.join("home/.redvig/index").exists());
}

#[test]
fn mcp_gives_the_same() {
    let repo = Repo::new("mcp");
    let mut child = repo.command("").arg("mcp").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut id = 0;
    let mut call = |args: &[&str]| {
        id += 1;
        let params = json!({ "name": args[0], "arguments": { "args": &args[1..], "cwd": repo.root } });
        writeln!(stdin, "{}", json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": params })).unwrap();
        let answer: Value = serde_json::from_str(&stdout.next().unwrap().unwrap()).unwrap();
        let r = &answer["result"];
        (r["content"][0]["text"].as_str().unwrap().to_string(), r["isError"].as_bool().unwrap())
    };
    let all = [
        &["outline", "java/shop/Shop.java"][..],
        &["symbols", "S"],
        &["def", "java/shop/Shop.java:8:22"],
        &["refs", "Item"],
        &["package"],
        &["package", "shop"],
        &["symbols", "--glob", "shop.**"],
        &["refs", "--camel", "It"],
    ];
    for args in all {
        assert_eq!(call(args), (repo.ok(args), false), "{args:?}");
    }
    // A server that has the symbols open sees a change, a renewal, and damage.
    repo.write("java/shop/New.java", "package shop; class New { Item item; }");
    assert!(call(&["def", "New"]).0.contains("java/shop/New.java:1: class shop.New"));
    (0..300).for_each(|i| repo.write(&format!("many/M{i}.java"), "class M { Item item; }"));
    assert!(call(&["refs", "Item"]).0.starts_with("304 uses"));
    assert_eq!(call(&["index", "clear"]).0, "deleted\n");
    assert!(call(&["refs", "Item"]).0.starts_with("304 uses"));
    // Nothing found is an answer; a wrong call is an error.
    let (text, failed) = call(&["symbols", "Absent"]);
    assert!(text.contains("no declaration matches Absent") && !failed, "{text}");
    assert!(call(&["def", "java/shop/Shop.java:1:1"]).1);
    drop(stdin);
    assert!(child.wait().unwrap().success());
}

#[test]
fn packages_have_the_names_of_their_build() {
    let repo = Repo::new("packages");
    repo.write("go.mod", "module example.org/app\n\ngo 1.24\n");
    repo.write("main.go", "package main\n\nimport \"example.org/app/pkg/plan\"\n\nfunc main() { plan.Run() }\n");
    repo.write("pkg/plan/plan.go", "package plan\n\nfunc Run() {}\n");
    repo.write("pkg/plan/plan_test.go", "package plan_test\n\nimport \"example.org/app/pkg/plan\"\n\nfunc TestRun() { plan.Run() }\n");
    // A module in a module, and one that is vendored.
    repo.write("staging/lib/go.mod", "// The library.\nmodule example.org/lib // moved\n");
    repo.write("staging/lib/plan/lib.go", "package plan\n\nfunc Run() {}\n");
    repo.write("vendor/example.net/yaml.v3/y.go", "package yaml\n\nfunc Run() {}\n");
    repo.write("py/top/__init__.py", "");
    repo.write("py/top/sub/__init__.py", "");
    repo.write("py/top/sub/work.py", "def work(): pass\n");
    repo.write("py/top/loose/script.py", "def script(): pass\n");
    repo.write("rs/Cargo.toml", "[workspace]\nmembers = [\"*\"]\n");
    repo.write("rs/one/Cargo.toml", "[package]\nname = \"big-one\"\n");
    repo.write("rs/one/src/lib.rs", "pub mod sync;\n");
    repo.write("rs/one/src/sync/mod.rs", "mod lock;\npub fn wait() {}\n");
    repo.write("rs/one/src/sync/lock.rs", "pub fn lock() {}\n");
    repo.write("rs/one/build.rs", "fn main() {}\n");
    repo.write("rs/two/Cargo.toml", "[package]\nname = \"two\"\n");
    repo.write("rs/two/src/main.rs", "use big_one::sync::wait;\nfn main() { wait() }\n");
    let packages = |args: &[&str]| repo.same(&[&["package"], args].concat());

    let go = "\
example.org/app: 1 file in . (package main)
example.org/app/pkg/plan: 1 file in pkg/plan
example.org/app/pkg/plan_test: 1 file in pkg/plan
example.org/lib/plan: 1 file in staging/lib/plan
example.net/yaml.v3: 1 file in vendor/example.net/yaml.v3 (package yaml)
";
    let sorted = |text: &str| { let mut l: Vec<_> = text.lines().map(String::from).collect(); l.sort(); l };
    assert_eq!(sorted(&packages(&["-t", "go"])), sorted(go));
    let plan = "example.org/app/pkg/plan: 1 file in pkg/plan\npkg/plan/plan.go: 1 declaration\n";
    assert_eq!(packages(&["example.org/app/pkg/plan"]), plan);
    let both = "\
pkg/plan: 2 files
package example.org/app/pkg/plan: 1 file in pkg/plan
package example.org/app/pkg/plan_test: 1 file in pkg/plan
pkg/plan/plan.go: 1 declaration
pkg/plan/plan_test.go: 1 declaration
imports example.org/app/pkg/plan in 1 file
";
    assert_eq!(packages(&["pkg/plan"]), both);
    // Two packages call themselves so.
    assert_eq!(packages(&["plan"]), "example.org/app/pkg/plan: 1 file in pkg/plan\nexample.org/lib/plan: 1 file in staging/lib/plan\n");
    assert!(packages(&["yaml"]).starts_with("example.net/yaml.v3: 1 file in vendor/example.net/yaml.v3 (package yaml)\nvendor/"));
    assert_eq!(packages(&["--glob", "example.org/lib/**"]), "example.org/lib/plan: 1 file in staging/lib/plan\n");
    assert_eq!(packages(&["-e", "^yaml$"]).lines().count(), 1);

    let found = |package: &str| repo.same(&["symbols", "-p", package, "-t", "go", "^Run"]);
    assert_eq!(["example.org/app", "staging/lib", "plan", "example.org/ap"].map(|p| found(p).lines().count()), [1, 1, 2, 0]);
    assert_eq!(repo.same(&["refs", "-p", "plan_test", "Run"]).lines().count(), 2);

    // The import path tells the two directories with the name `plan` apart.
    let def = repo.same(&["def", &repo.place("main.go", "Run()")]);
    assert!(def.contains("pkg/plan/plan.go:3: function Run: func Run() [imported]"), "{def}");
    assert_eq!(def.matches("[imported]").count(), 1, "{def}");

    for (file, first) in [
        ("main.go", "package main (example.org/app)"),
        ("pkg/plan/plan_test.go", "package plan_test (example.org/app/pkg/plan_test)"),
        ("staging/lib/plan/lib.go", "package plan (example.org/lib/plan)"),
        ("py/top/sub/work.py", "package top.sub"),
        ("py/top/loose/script.py", "1: def script():"),
    ] {
        assert_eq!(repo.same(&["outline", file]).lines().next(), Some(first), "{file}");
    }

    assert_eq!(packages(&["top.sub"]), "top.sub: 2 files in py/top/sub\npy/top/sub/__init__.py: 0 declarations\npy/top/sub/work.py: 1 declaration\n");
    assert_eq!(packages(&["py/top/sub"]), packages(&["top.sub"]));
    assert!(packages(&["py/top/loose"]).starts_with("py/top/loose: 1 file\n"));

    let wait = repo.place("rs/two/src/main.rs", "wait() }");
    assert_eq!(packages(&["big_one::sync"]), "big_one::sync: 1 file in rs/one/src/sync\nrs/one/src/sync/mod.rs: 2 declarations\n");
    assert!(packages(&["rs/one/src/sync"]).starts_with("rs/one/src/sync: 2 files\npackage big_one::sync: 1 file in"));
    assert_eq!(packages(&["--glob", "big_one::**"]).lines().count(), 2);
    assert_eq!(packages(&["--glob", "big_one::*"]).lines().count(), 1);
    assert_eq!(names(&repo.same(&["symbols", "-p", "big_one::sync", "-k", "function", ""])), ["lock", "wait"]);
    // No file is in the package itself.
    assert_eq!(packages(&["example.org/app/pkg"]).lines().count(), 2);
    assert_eq!(packages(&["pkg"]), packages(&["example.org/app/pkg"]));
    assert!(packages(&["rs/one"]).starts_with("rs/one: 1 file\n"));
    assert_eq!(repo.same(&["outline", "rs/one/src/sync/lock.rs"]).lines().next(), Some("package big_one::sync::lock"));
    assert!(repo.same(&["def", &wait]).contains("[imported]"));
    repo.write("rs/one/Cargo.toml", "[package]\nname = \"big-one\"\n[lib]\nname = \"small\"\n");
    assert!(packages(&["small::sync"]).starts_with("small::sync: 1 file"));
    assert!(repo.same(&["def", &wait]).contains("[elsewhere]"));

    repo.write("js/package.json", "{ \"workspaces\": [\"*\"] }");
    repo.write("js/ui/package.json", "{ \"name\": \"@shop/ui\", \"main\": \"dist/index.js\" }");
    repo.write("js/ui/src/index.ts", "export * from './button';\n");
    repo.write("js/ui/src/button.tsx", "export function Button() { return null; }\n");
    repo.write("js/ui/src/defs/size.ts", "export type Size = number;\n");
    repo.write("js/app/package.json", "{ \"name\": \"app\" }");
    repo.write("js/app/main.js", "import { Button } from '@shop/ui';\nimport { Size } from '@shop/ui/lib/defs/size';\nButton(Size);\n");
    repo.write("js/other/button.js", "function Button() {}\nclass Size {}\n");
    assert_eq!(packages(&["@shop/ui/src/defs"]), "@shop/ui/src/defs: 1 file in js/ui/src/defs\njs/ui/src/defs/size.ts: 1 declaration\n");
    assert_eq!(packages(&["@shop/ui"]), "@shop/ui/src: 2 files in js/ui/src\n@shop/ui/src/defs: 1 file in js/ui/src/defs\n");
    assert_eq!(packages(&["js/other"]), "js/other: 1 file\njs/other/button.js: 2 declarations\n");
    assert_eq!(repo.same(&["outline", "js/ui/src/button.tsx"]).lines().next(), Some("package @shop/ui/src"));
    let (button, size) = (repo.place("js/app/main.js", "Button(Size"), repo.place("js/app/main.js", "Size)"));
    let tags = |place: &str| repo.same(&["def", place]).lines().skip(1).map(|l| l[l.rfind('[').unwrap()..].to_string()).collect::<Vec<_>>();
    assert_eq!((tags(&button), tags(&size)), (vec!["[imported]".into(), "[elsewhere]".into()], vec!["[imported]".to_string(), "[elsewhere]".into()]));
    repo.write("js/ui/package.json", "{ \"name\": \"@shop/widgets\" }");
    assert_eq!(tags(&button), ["[elsewhere]", "[elsewhere]"]);
    assert_eq!(repo.run(&["package", "@shop/ui"]).status.code(), Some(1));
    assert!(packages(&["@shop/widgets/src"]).starts_with("@shop/widgets/src: 2 files"));

    // Other files name the package, and none of the sources changes here.
    repo.write("go.mod", "module example.com/renamed\n");
    assert!(packages(&["example.com/renamed/pkg/plan"]).starts_with("example.com/renamed/pkg/plan: 1 file"));
    assert_eq!(repo.run(&["package", "example.org/app/pkg/plan"]).status.code(), Some(1));
    fs::remove_file(repo.root.join("staging/lib/go.mod")).unwrap();
    assert!(packages(&["staging/lib/plan"]).starts_with("example.com/renamed/staging/lib/plan: 1 file"));
    repo.write("py/top/loose/__init__.py", "");
    assert!(packages(&["py/top/loose"]).starts_with("top.loose: 2 files"));
    fs::remove_file(repo.root.join("py/top/__init__.py")).unwrap();
    assert!(packages(&["py/top/sub"]).starts_with("sub: 2 files"));
    fs::remove_file(repo.root.join("go.mod")).unwrap();
    assert!(packages(&["pkg/plan"]).starts_with("pkg/plan: 2 files\npackage pkg/plan: 1 file"));
}
