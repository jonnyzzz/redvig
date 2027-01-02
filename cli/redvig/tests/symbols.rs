//! `outline`, `symbols`, `def`, `refs`, and `package` on real trees (specs/cli/symbols.md): the same
//! answers with and without the index, after any change on the disk, and over MCP.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Output, Stdio};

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

/// `redvig mcp`, which keeps the index open between the calls.
struct Server {
    child: Child,
    lines: std::io::Lines<BufReader<ChildStdout>>,
    root: PathBuf,
}

impl Server {
    fn new(repo: &Repo) -> Server {
        let mut child = repo.command("").arg("mcp").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        let lines = BufReader::new(child.stdout.take().unwrap()).lines();
        Server { child, lines, root: repo.root.clone() }
    }

    /// The text, and whether it is an error.
    fn call(&mut self, args: &[&str]) -> (String, bool) {
        let params = json!({ "name": args[0], "arguments": { "args": &args[1..], "cwd": self.root } });
        let request = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params });
        writeln!(self.child.stdin.as_mut().unwrap(), "{request}").unwrap();
        let answer: Value = serde_json::from_str(&self.lines.next().unwrap().unwrap()).unwrap();
        let r = &answer["result"];
        (r["content"][0]["text"].as_str().unwrap().to_string(), r["isError"].as_bool().unwrap())
    }

    fn end(mut self) {
        drop(self.child.stdin.take());
        assert!(self.child.wait().unwrap().success());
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
    // Several files, each under its name; one that fails does not hide the others.
    let shop = format!("java/shop/Shop.java:\n{expected}");
    assert!(repo.same(&["outline", "java/shop/Shop.java", "java/shop/Closeable.java"]).starts_with(&format!("{shop}java/shop/Closeable.java:\npackage shop\n")));
    let some = repo.run(&["outline", "absent.c", "java/shop/Shop.java"]);
    assert_eq!((some.status.code(), String::from_utf8(some.stdout).unwrap()), (Some(2), shop));
    assert!(String::from_utf8_lossy(&some.stderr).contains("absent.c"));
    for (args, code) in [(&["outline", "README.md"][..], 2), (&["outline", "absent.c"], 2), (&["outline"], 2), (&["outline", "--deep", "c/main.c"], 2)] {
        assert_eq!(repo.run(args).status.code(), Some(code), "{args:?}");
    }
}

#[test]
fn outline_is_short_for_lines_and_for_many_declarations() {
    let repo = Repo::new("outline-short");
    let head = "package shop\n6-16: public class Shop implements Closeable\n";
    let sell = "8-13:   public void sell(Item item)\n";
    assert_eq!(repo.same(&["outline", "java/shop/Shop.java:9"]), format!("{head}{sell}"));
    // Lines of one file in one or several arguments, each declaration once.
    let two = format!("{head}{sell}14:   void audit(int size, int count)\n");
    assert_eq!(repo.same(&["outline", "java/shop/Shop.java:14,9,10"]), two);
    assert_eq!(repo.same(&["outline", "java/shop/Shop.java:9", "java/shop/Shop.java:14"]), two);
    let none = repo.run(&["outline", "java/shop/Shop.java:1"]);
    assert_eq!((none.status.code(), &none.stdout[..]), (Some(0), &b"package shop\n"[..]));
    assert!(String::from_utf8_lossy(&none.stderr).contains("line 1 is in no declaration"));
    // More than 100 declarations: every one is still there, with its lines.
    let methods: String = (0..120).map(|i| format!("    void method{i}(int first, String second) {{ }}\n")).collect();
    repo.write("Many.java", &format!("class Many {{\n{methods}}}\nclass Last {{\n    int only;\n}}\n"));
    let many = repo.run(&["outline", "Many.java"]);
    let text = String::from_utf8(many.stdout).unwrap();
    for i in 0..120 {
        assert!(text.contains(&format!("{} method{i}", i + 2)), "{i}: {text}");
    }
    assert!(text.starts_with("1-122: class Many\n  2 method0, 3 method1, ") && text.ends_with("123-125: class Last\n  124 only\n"), "{text}");
    assert!(text.lines().count() < 25 && !text.contains("second"), "{text}");
    assert!(String::from_utf8_lossy(&many.stderr).contains("--full"));
    assert_eq!(repo.ok(&["outline", "--full", "Many.java"]).matches("String second").count(), 120);
    assert_eq!(repo.ok(&["outline", "Many.java:5"]), "1-122: class Many\n5:   void method3(int first, String second)\n");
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
    for args in [&["symbols", "("][..], &["symbols", "-k", "thing", "x"], &["symbols", "-t", "cobol", "x"], &["symbols", "x", "absent/"], &["symbols"]] {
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
    let places = |a: String| a.lines().skip(1).filter(|l| !l.contains(": declaration [")).map(|l| l.split(": ").next().unwrap().to_string()).collect::<Vec<_>>();
    for pattern in [&["-e", "^Item$"][..], &["--glob", "Item"], &["-e", "-i", "^ITEM$"]] {
        assert_eq!(places(repo.same(&[&["refs"], pattern].concat())), places(repo.same(&["refs", "Item"])), "{pattern:?}");
    }
    assert_eq!(repo.same(&["refs", "-p", "shop.store", "Item"]).lines().count(), 4);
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

    // Kotlin and Java use each other: Java finds the functions of shop.kt in `ShopKt`.
    repo.write("kt/shop/shop.kt", "package kt.shop\nclass Shop { fun open() {}\n  companion object { fun make() = Shop() } }\nfun close(s: Shop) {}\n");
    repo.write("kt/shop/Other.java", "package kt.shop;\npublic class Other { static void run() { ShopKt.close(Shop.Companion.make()); } }\n");
    repo.write("kt/till/till.kt", "package kt.till\nimport kt.shop.Other\nimport kt.shop.close as shut\nimport kt.shop.Shop.Companion.make\nfun close() {}\nfun f() { shut(make()); Other.run(); close() }\n");
    repo.write("kt/till/T.java", "package kt.till;\nimport static kt.shop.ShopKt.close;\nimport kt.shop.Shop;\nclass T { Shop shop; void f() { close(shop); } }\n");
    let (kotlin, java) = ("kt/till/till.kt", "kt/till/T.java");
    assert_eq!(def(kotlin, "shut(")[0], "kt/shop/shop.kt [imported]");
    assert_eq!(def(kotlin, "make("), ["kt/shop/shop.kt [imported]"]);
    assert_eq!(def(kotlin, "Other.run"), ["kt/shop/Other.java [imported]"]);
    assert_eq!(def(kotlin, "close() }")[0], "kt/till/till.kt [same file]");
    assert_eq!(def(java, "close(shop")[0], "kt/shop/shop.kt [imported]");
    assert_eq!(def(java, "Shop shop")[0], "kt/shop/shop.kt [imported]");

    // C#: a namespace sees what is around it, `using` opens another one, and a file can have several.
    repo.write("cs/Shop.cs", "using Acme.Goods;\nusing Cost = Acme.Money.Price;\nnamespace Acme.Shop.Web;\n\n[Old] [property: Marked(1)]\nclass Till { Item item; Base b; Cost cost; Far far; void Old() { } }\n");
    repo.write("cs/Goods.cs", "namespace Acme.Goods { public class Item { } }\nnamespace Acme.Other { public class Item { } class Far { } }\n");
    repo.write("cs/Base.cs", "namespace Acme.Shop { class Base { } class OldAttribute : Attribute { } class MarkedAttribute { } }\n");
    repo.write("cs/Price.cs", "namespace Acme.Money;\nclass Price { }\n#if NET\nclass Tax { }\n#else\nclass OldTax { Old old; Item item; }\n#endif\n");
    let till = "cs/Shop.cs";
    assert_eq!(def(till, "Item item"), ["cs/Goods.cs [wildcard import]", "cs/Goods.cs [elsewhere]"]);
    assert_eq!(def(till, "Base b"), ["cs/Base.cs [same package]"]);
    assert_eq!(def(till, "Cost cost"), ["cs/Price.cs [imported]"]);
    assert_eq!(def(till, "Far far"), ["cs/Goods.cs [elsewhere]"]);
    assert_eq!(def(till, "Old] "), ["cs/Base.cs [same package]"]);
    assert_eq!(def(till, "Marked("), ["cs/Base.cs [same package]"]);
    let lines = |name: &str| repo.same(&["refs", name, "cs"]).lines().skip(1).filter_map(|l| Some(l.split_once(": ")?.0.to_string())).collect::<Vec<_>>();
    assert_eq!((lines("OldAttribute"), lines("MarkedAttribute")), (vec!["cs/Shop.cs:5".to_string()], vec!["cs/Shop.cs:5".to_string()]));
    assert_eq!(names(&repo.same(&["symbols", "-t", "cs", "^(Item|OldTax)$"])), ["Acme.Goods.Item", "Acme.Other.Item", "Acme.Money.OldTax"]);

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
    assert_eq!(names(&repo.same(&["symbols", "-t", "cpp", "^(ring|size)$"])), ["till.Till.ring", "till.Till.size", "till.Till.ring"]);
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
    // `disk` is imported too, but `Shop` comes from `crate::shop`.
    assert_eq!(def(main, "Shop::open"), ["rs/app/src/shop/mod.rs [imported]", "rs/warehouse/src/disk.rs [elsewhere]"]);
    assert_eq!(def(main, "save(Root)"), ["rs/warehouse/src/disk.rs [imported]", "rs/warehouse/src/lib.rs [elsewhere]"]);
    // `std::disk` is not the `disk` of this repository.
    assert_eq!(def(main, "load() }"), ["rs/warehouse/src/disk.rs [elsewhere]"]);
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

/// The first line of `def` for a place, and the candidates without their text.
fn believed(repo: &Repo, file: &str, text: &str) -> (String, Vec<String>) {
    let out = repo.same(&["def", &repo.place(file, text)]);
    let (head, rest) = out.split_once('\n').unwrap();
    let tag = |l: &str| format!("{}{}", l.split(": ").next().unwrap(), l.rfind(" [").map_or("", |i| &l[i..]));
    (head.to_string(), rest.lines().map(tag).collect())
}

/// What an import names decides, and what it contradicts is never offered as the declaration.
#[test]
fn def_believes_the_import() {
    let repo = Repo::new("believe");
    let def = |file: &str, text: &str| believed(&repo, file, text);
    // An alias leads to the name that it stands for.
    repo.write("py/m.py", "def real_name(): pass\ndef close(): pass\nclass Till:\n    def close(self): pass\n");
    repo.write("py/other.py", "def nick(): pass\nclass Till:\n    def close(self): pass\n");
    repo.write("py/use.py", "from .m import real_name as nick, close\nfrom . import m as store\nimport os.path as far\nnick(); close(); store.real_name(); far()\n");
    let real = ["py/m.py:1 [imported]"];
    for text in ["nick,", "nick(", "real_name as", "real_name("] {
        assert_eq!(def("py/use.py", text).1, real, "{text}");
    }
    assert_eq!(def("py/use.py", "nick(").0, "1 candidate by the name real_name, which is nick here");
    // A method is not what `from m import close` names.
    assert_eq!(def("py/use.py", "close()").1, ["py/m.py:2 [imported]"]);
    // One of them at a time: each uses the declarations of the other.
    for e in ["js", "ts"] {
        let repo = Repo::new(&format!("believe-{e}"));
        let def = |file: &str, text: &str| believed(&repo, file, text);
        repo.write(&format!("{e}/m.{e}"), "export function real() {}\nexport const open = 1;\n");
        repo.write(&format!("{e}/other.{e}"), "export function nick() {}\nexport class Till { open() {} real() {} }\nexport function real() {}\n");
        repo.write(&format!("{e}/use.{e}"), &format!("import {{ real as nick, open }} from './m.{e}';\nimport * as all from './m.{e}';\nimport {{ gone }} from './m.{e}';\nnick(); use(open); all.real(); gone();\n"));
        repo.write(&format!("{e}/far.{e}"), "export function gone() {}\n");
        let (file, m, other, far) = (format!("{e}/use.{e}"), format!("{e}/m.{e}"), format!("{e}/other.{e}"), format!("{e}/far.{e}"));
        assert_eq!(def(&file, "nick(").1, [format!("{m}:1 [imported]"), format!("{other}:3 [same package]")]);
        assert_eq!(def(&file, "open)").1, [format!("{m}:2 [imported]")]);
        assert_eq!(def(&file, "real(").1[0], format!("{m}:1 [imported]"));
        let (head, rest) = def(&file, "gone()");
        assert_eq!(head, format!("no declaration of gone found in ./m.{e}, which is imported here; 1 other by this name"));
        assert_eq!(rest, [format!("{far}:1 [same package]")]);
    }
    // The package before the name decides. Both are imported.
    repo.write("go/go.mod", "module example.org/go\n");
    repo.write("go/labels/labels.go", "package labels\ntype Set map[string]string\nconst Unknown = 1\n");
    repo.write("go/fields/fields.go", "package fields\ntype Set map[string]string\ntype Unknown int\n");
    repo.write("go/use/use.go", "package use\nimport (\n\t\"example.org/go/fields\"\n\tl \"example.org/go/labels\"\n\t\"errors\"\n)\nvar a l.Set // one\nvar b fields.Set // two\nvar c = new(l.Unknown)\nvar d = errors.Lost()\n");
    repo.write("go/lost/lost.go", "package lost\nfunc Lost() {}\n");
    assert_eq!(def("go/use/use.go", "Set // one").1, ["go/labels/labels.go:2 [imported]", "go/fields/fields.go:2 [elsewhere]"]);
    assert_eq!(def("go/use/use.go", "Set // two").1, ["go/fields/fields.go:2 [imported]", "go/labels/labels.go:2 [elsewhere]"]);
    // `new` takes a value too.
    assert_eq!(def("go/use/use.go", "Unknown)").1, ["go/labels/labels.go:3 [imported]", "go/fields/fields.go:3 [elsewhere]"]);
    assert_eq!(def("go/use/use.go", "Lost()").0, "no declaration of Lost found in errors, which is imported here; 1 other by this name");
    // Also before the one of this file.
    repo.write("go/own/own.go", "package own\nimport \"example.org/go/labels\"\ntype Set struct{}\nvar a labels.Set // one\n");
    assert_eq!(def("go/own/own.go", "Set // one").1, ["go/labels/labels.go:2 [imported]", "go/own/own.go:3 [same file]", "go/fields/fields.go:2 [elsewhere]"]);
    // What a macro declares is not found.
    repo.write("rs/Cargo.toml", "[package]\nname = \"rs\"\n");
    repo.write("rs/src/lib.rs", "mod report;\nmod daemon;\nmod call;\n");
    repo.write("rs/src/report.rs", "wire! { pub enum Status { Done } }\npub struct Real;\npub fn make() {}\n");
    repo.write("rs/src/daemon.rs", "pub struct Status;\npub struct Nick;\npub fn make() {}\n");
    repo.write("rs/src/call.rs", "use crate::report::Status;\nuse crate::{report::{Real as Nick, make}, daemon};\nfn f(s: Status) -> Nick { make(); daemon::make(); crate::report::make() }\n");
    let (head, rest) = def("rs/src/call.rs", "Status)");
    assert_eq!(head, "no declaration of Status found in crate::report, which is imported here; 1 other by this name");
    assert_eq!(rest, ["rs/src/daemon.rs:1 [same package]"]);
    assert_eq!(def("rs/src/call.rs", "Nick {").1, ["rs/src/report.rs:2 [imported]"]);
    assert_eq!(def("rs/src/call.rs", "make(); d").1, ["rs/src/report.rs:3 [imported]", "rs/src/daemon.rs:3 [same package]"]);
    assert_eq!(def("rs/src/call.rs", "make(); c").1, ["rs/src/daemon.rs:3 [imported]", "rs/src/report.rs:3 [same package]"]);
    assert_eq!(def("rs/src/call.rs", "make() }").1, ["rs/src/report.rs:3 [imported]", "rs/src/daemon.rs:3 [same package]"]);
    // The same in Java, for a class of the JDK.
    repo.write("java/other/List.java", "package other;\nclass List {}\n");
    repo.write("java/use/Use.java", "package use;\nimport java.util.List;\nclass Use { List list; }\n");
    assert_eq!(def("java/use/Use.java", "List list").0, "no declaration of List found in java.util, which is imported here; 1 other by this name");
}

/// The namespaces are part of a name in C++, wherever it is declared.
#[test]
fn namespaces_are_in_the_names() {
    let repo = Repo::new("namespaces");
    repo.write("box.hpp", "namespace acme::shop {\nclass Box { void run(); };\n}\nnamespace acme { namespace shop { namespace {\nint hidden;\n} } }\nnamespace a::b::c { int deep; }\n");
    repo.write("box.cpp", "namespace acme::shop {\nvoid Box::run() {}\n}\n");
    repo.write("other.cpp", "class Box {};\n");
    assert_eq!(names(&repo.same(&["symbols", "^(Box|run|hidden|deep)$"])), ["acme.shop.Box.run", "acme.shop.Box", "acme.shop.Box.run", "acme.shop.hidden", "a.b.c.deep", "Box"]);
    for name in ["acme::shop::Box", "shop::Box", "acme.shop.Box"] {
        assert_eq!(repo.same(&["def", name]), "1 candidate by the name ".to_string() + name + "\nbox.hpp:2: class acme.shop.Box: class Box\n");
    }
    assert_eq!(repo.same(&["def", "acme::shop::Box::run"]).lines().count(), 3);
    assert_eq!(names(&repo.same(&["symbols", "--glob", "acme.shop.*"])).len(), 2);
}

#[test]
fn refs_and_packages() {
    let repo = Repo::new("refs");
    let expected = "\
3 uses of the name Item; 2 declarations have it, and the number of its own stands at 2 of the uses: for the others the syntax does not tell it; rg -w Item finds no other line
java/other/Item.java:2: declaration [1]: class other.Item: class Item
java/shop/model/Item.java:2: declaration [2]: class shop.model.Item: public class Item
java/shop/Shop.java:3: import [2]: import shop.model.Item;
java/shop/Shop.java:8: type [2] in Shop.sell (8-13): public void sell(Item item) {
java/shop/store/Store.java:2: type in Store.open: public interface Store { Store open(shop.model.Item item); }
";
    assert_eq!(repo.same(&["refs", "Item"]), expected);
    assert_eq!(repo.same(&["refs", "-k", "call", "audit"]).lines().filter(|l| l.contains(": call")).count(), 1);
    assert_eq!(repo.run(&["refs", "-k", "inherit", "audit"]).status.code(), Some(1));
    // The local variables called `size` and `count` are no uses of the field and the method.
    let size = repo.same(&["refs", "size", "java"]);
    let size: Vec<&str> = size.lines().filter(|l| !l.contains(": declaration [")).collect();
    assert_eq!(size.get(1).copied(), Some("java/shop/Shop.java:9: call [2] in Shop.sell (8-13): int size = item.size();"));
    assert!(size.iter().skip(2).all(|l| l.contains(": code: ") || l.contains(": comment: ")), "{size:?}");
    assert!(repo.same(&["refs", &repo.place("java/shop/model/Item.java", "size")]).starts_with("shop.model.Item.size: "));
    assert!(repo.same(&["refs", &repo.place("java/shop/Shop.java", "item)")]).contains("local variable or parameter item"));
    assert_eq!(repo.run(&["refs", "main"]).status.code(), Some(1));
    // A qualified name has the answer of its last part, after a line that says so.
    let by_last = repo.same(&["refs", "Item.size"]);
    let (first, rest) = by_last.split_once('\n').unwrap();
    // Uses in languages that cannot call Java are left out.
    assert!(first.starts_with("Item.size: 2 uses of size left out, of types that are neither above nor below it"), "{first}");
    assert!(rest.contains("surely Item.size, 1:\njava/shop/Shop.java:9: call"), "{rest}");
    assert_eq!(repo.run(&["refs", "Shop.java"]).status.code(), Some(2));
    assert_eq!(repo.run(&["refs", "Item."]).status.code(), Some(2));
    // An empty answer says when only the filter made it empty.
    let nothing = |args: &[&str]| {
        let o = repo.run(args);
        assert_eq!(o.status.code(), Some(1), "{args:?}");
        String::from_utf8(o.stderr).unwrap()
    };
    assert!(nothing(&["refs", "-k", "inherit", "audit"]).contains("refs: nothing inherits from audit in "));
    assert!(nothing(&["refs", "-k", "inherit,type", "audit"]).contains("refs: no use of audit with -k inherit,type; the whole repository has 1"));
    // The path of the declaration is not where the uses are.
    let there = nothing(&["refs", "-k", "call", "-l", "size", "java/shop/model/Item.java"]);
    assert!(there.contains("no use of size with this path and -k call; "), "{there}");
    assert!(there.contains("; size is declared there, and refs Item.size without the path has its uses"), "{there}");
    assert!(!nothing(&["refs", "Item", "c"]).contains("declared there"));
    assert!(nothing(&["refs", "Item", "c"]).contains("the whole repository has 3"));
    assert!(nothing(&["refs", "absent", "java"]).contains("refs: no use of absent in "));
    assert!(nothing(&["def", "Shop.size"]).contains(" of size: ask for that name alone"));
    assert!(!nothing(&["def", "Shop.absent"]).contains("ask for"));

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

/// Every line with the word is in the answer, with what is around the word.
#[test]
fn refs_has_every_line_with_the_word() {
    let repo = Repo::new("every-line");
    repo.write("every/a.c", "#define CALL(x) lonely(x)\nint lonely(int a);\n/* lonely is slow */\nint f(void) { log(\"lonely\"); return lonely(1); }\n");
    repo.write("every/b.c", "int g(int lonely) { return lonely; }\nint lonelyish;\n");
    repo.write("every/notes.md", "Use lonely, not lonely().\n");
    repo.write("every/src/test/T.java", "class T { void f() { lonely(); } }\n");
    repo.write("every/.hidden.md", "lonely\n");
    repo.write("every/image.bin", "a\0lonely\n");
    // The names of the files alone: with a use, or with a line that can be one.
    let files = repo.run(&["refs", "-l", "lonely"]);
    assert_eq!(String::from_utf8(files.stdout).unwrap(), "every/a.c\nevery/b.c\nevery/src/test/T.java\n");
    assert!(String::from_utf8(files.stderr).unwrap().starts_with("refs: 2 uses of the name lonely; "));
    let expected = "\
2 uses of the name lonely; 1 declaration has it; 4 other lines have the word (1 macro, 1 code, 1 comment, 1 text), and rg -w lonely finds no more
every/a.c:4: call in f: int f(void) { log(\"lonely\"); return lonely(1); }
every/src/test/T.java:1: call in T.f: class T { void f() { lonely(); } }
every/a.c:1: macro: #define CALL(x) lonely(x)
every/b.c:1: code: int g(int lonely) { return lonely; }
every/a.c:3: comment: /* lonely is slow */
every/notes.md:1: text: Use lonely, not lonely().
";
    assert_eq!(repo.same(&["refs", "lonely"]), expected);
    // The lines of the function around each use, also when functions follow each other or lie in each other.
    repo.write("lines/a.py", "def outer():\n    x = distant()\n    def inner():\n        a = 1\n        return distant()\n    return distant()\ndistant()\n");
    let distant = repo.same(&["refs", "distant"]);
    assert_eq!(distant.lines().skip(1).collect::<Vec<_>>(), [
        "lines/a.py:2: call in outer (1-6): x = distant()",
        "lines/a.py:5: call in outer.inner (3-5): return distant()",
        "lines/a.py:6: call in outer (1-6): return distant()",
        "lines/a.py:7: call: distant()",
    ]);
    // One kind of use: what cannot be one is only counted.
    let calls = repo.same(&["refs", "-k", "call", "lonely"]);
    assert_eq!(calls.lines().skip(1).collect::<Vec<_>>(), expected.lines().skip(1).take(4).collect::<Vec<_>>());
    let head = repo.same(&["refs", "--no-tests", "lonely"]);
    assert!(head.starts_with("1 use of the name lonely; 1 declaration has it; 1 in tests left out; 4 other lines"), "{head}");
    assert!(!head.contains("T.java"));
    // No use at all is no reason to take it for unused.
    repo.write("only/a.c", "#define CALL(x) unseen(x)\n");
    let o = repo.run(&["refs", "unseen"]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(String::from_utf8(o.stdout).unwrap(), "no use of unseen that the syntax shows; 1 other line has the word (1 macro), and rg -w unseen finds no more\nonly/a.c:1: macro: #define CALL(x) unseen(x)\n");
    // Too many to show are counted.
    repo.write("many/a.md", &"plenty\n".repeat(70));
    repo.write("many/b.md", &"heaps\n".repeat(400));
    repo.write("many/a.c", "int f(void) { return plenty() + heaps(); }\n");
    let many = repo.same(&["refs", "plenty"]);
    assert!(many.ends_with("10 more: rg -nw plenty\n") && many.lines().count() == 63, "{many}");
    let heaps = repo.same(&["refs", "heaps"]);
    assert!(heaps.starts_with("1 use of the name heaps; no declaration here has it; 400 other lines have the word, not shown: rg -nw heaps\n") && heaps.lines().count() == 2, "{heaps}");
}

#[test]
fn inherit_goes_down_all_levels() {
    let repo = Repo::new("levels");
    repo.write("in/Top.java", "interface Top {}\nclass Middle implements Top {}\n");
    repo.write("in/Low.java", "class Low extends Middle {}\nclass Lowest extends Low {}\nclass Middle2 { class Low {} }\n");
    repo.write("in/loop.py", "class Ring(Ring): pass\n");
    let all = repo.same(&["refs", "-k", "inherit", "Top"]);
    let lines: Vec<&str> = all.lines().skip(1).collect();
    assert_eq!(lines, [
        "in/Low.java:1: inherit in Low through Middle: class Low extends Middle {}",
        "in/Low.java:2: inherit in Lowest through Low (2 types have this name): class Lowest extends Low {}",
        "in/Top.java:2: inherit in Middle: class Middle implements Top {}",
    ]);
    // The way down goes through files that the path leaves out.
    assert_eq!(repo.same(&["refs", "-k", "inherit", "Top", "in/Low.java"]).lines().count(), 3);
    assert_eq!(repo.same(&["refs", "-k", "inherit", "Ring"]).lines().count(), 2);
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

/// Each text is one way to lose a use, mostly because a local variable has the same name. The numbers are the lines
/// that `refs` has to show, and no others; the paths of imports come last.
#[test]
fn no_use_is_taken_for_a_local() {
    let repo = Repo::new("uses");
    let mut wrong = Vec::new();
    for (path, name, lines, text) in [
        // Names that a function takes from outside.
        ("global.py", "counter", "3 4 4 5", "counter = 0\ndef bump():\n    global counter\n    counter = counter + 1\n    return counter\ndef own():\n    counter = 1\n    return counter\n"),
        ("nested.py", "n", "4 5 5", "def outer():\n    n = 0\n    def inner():\n        global n\n        n = n + 1\n    return n\n"),
        ("inner.py", "make", "5 6", "def outer(flag):\n    def make():\n        return 1\n    if flag:\n        make = None\n    return make\n"),
        ("import.py", "dumps", "3 5 6", "def f():\n    try:\n        from fast import dumps\n    except ImportError:\n        dumps = None\n    return dumps\n"),
        ("extern.c", "total", "3 4", "int total;\nint f(void) {\n\textern int total;\n\treturn total;\n}\nint g(int total) { return total; }\n"),
        ("Anonymous.java", "size", "3", "class Anonymous {\n  Object f(int size) {\n    return new Object() { int size = 3; int g() { return size; } };\n  }\n  int h(int size) { return size; }\n}\n"),
        // What is evaluated outside of the scope that declares the name.
        ("default.py", "limit", "2 3 4", "limit = 5\ndef f(limit=limit): return limit\ndef g(limit: int = limit): return limit\nh = lambda limit=limit: limit\n"),
        ("later.py", "socket", "1 2", "import socket\ndef f(family=socket.AF_INET, socket=None):\n    return socket\n"),
        ("annotation.py", "size", "2 2", "size = int\ndef f(size: size) -> size:\n    return size\n"),
        ("each.py", "x", "2 3", "x = [1]\ny = [x for x in x]\nz = {x: 1 for x in x if x}\n"),
        ("own.go", "size", "4 8", "package a\nfunc size() int { return 1 }\nfunc f() {\n\tsize := size()\n\tif size := g(func() int { return size }); size > 0 {}\n\t_ = size\n}\nfunc h() { if size := size(); size > 0 {} }\n"),
        ("var.go", "obj", "4", "package a\nvar obj = 1\nfunc f() {\n\tvar obj = obj + 1\n\t_ = obj\n}\n"),
        ("range.go", "all", "3 4", "package a\nvar all []int\nfunc f() { for _, all := range all { _ = all } }\nfunc g(i any) { switch all := all.(type) { case int: _ = all } }\n"),
        ("Each.java", "items", "3", "class Each {\n  List items;\n  void f() { for (Item items : items) { use(items); } }\n}\n"),
        ("Is.java", "shop", "5 8", "class Is {\n  Shop shop;\n  void f(Object o) {\n    if (o instanceof Shop shop) { shop.a(); }\n    shop.b();\n    Object p = o instanceof Shop(int shop)\n      ? shop\n      : shop;\n  }\n}\n"),
        ("own.rs", "size", "3 7 8 9 9", "fn size() -> u32 { 4 }\nfn a() -> u32 {\n    let size = size();\n    size\n}\nfn b() {\n    let (size, _) = (size(), 1);\n    let Some(size) = Some(crate::size()) else { return };\n    if let Some(size) = f(crate::size) { size } else { crate::size };\n}\n"),
        ("else.rs", "none", "3 3 4", "static none: u32 = 1;\nfn a(x: Option<u32>) {\n    if let Some(none) = none { none } else { none };\n    for none in none { none; }\n}\n"),
        // A field, a macro, a module, or a type, whatever variables there are.
        ("member.rs", "size", "3 4 5 6 7 7 8", "struct Job { size: u32 }\nfn f(job: Job, size: u32) {\n    assert_eq!(job.size, size);\n    let job = Job { size };\n    let Job { size } = job;\n    vec![Job { size: size }];\n    vec![size::MAX, a::size];\n    size::max();\n    size;\n}\n"),
        ("constant.rs", "LIMIT", "4 4 5 5", "const LIMIT: u32 = 3;\nfn f(job: Job) {\n    match job {\n        Job { size: LIMIT, .. } => LIMIT,\n        LIMIT => LIMIT,\n    }\n}\n"),
        ("property.js", "size", "2 3 4 6", "function f(size) {\n  g({ size });\n  const { size: a } = h;\n  return { size, a };\n}\nfunction i(o) { const { size } = o; return size; }\n"),
        ("field.c", "work", "2 2 3", "struct job { int work; };\nvoid f(void *work) { struct job *j = container_of(work, struct job, work); }\nvoid g(void *work) { j->work = work; }\n"),
        ("tag.c", "key", "2 2 3", "struct key { int size; };\nint f(void *n) { struct key *key = rb_entry(n, struct key, size);\n\tg(struct key *, n);\n\treturn key->size; }\n"),
        ("macro.c", "min", "2 3", "#define min(a, b) ((a) < (b) ? (a) : (b))\nint f(int a) { int min = min(a, 1); return min; }\n#undef min /* gone */\n"),
        ("package.go", "shape", "3 4 5 2", "package a\nimport \"example.org/shape\"\nfunc f(shape shape.Circle) {}\nvar x shape.T\nfunc g() { shape.New() }\n"),
        ("case.py", "json", "1 4", "import json\ndef m(v):\n    match v:\n        case json.X: return 1\n"),
        ("pointer.c", "size", "5 7", "int size;\nint f(void (*of)(int size), int a) {\n\tint (*g)(int size) = a;\n\tint *h(int size);\n\treturn size; }\nint k(void (*of)(int size)) {\n\treturn size; }\n"),
        ("prototype.cpp", "size", "6 7", "struct Shop {\n  Shop(int size);\n  void set(int size);\n  Shop &with(int size);\n  template <class T> void add(int size);\n  int a() { return size; }\n  int b = size;\n  int size; };\n"),
        ("friend.cpp", "size", "4", "class Shop {\n  friend int size = 1;\n  int size;\n  int a() { return size; } };\n"),
        ("vexing.cpp", "limit", "2 3 4 5", "void f(int count) {\n  Generator<V> g(count * limit);\n  Rows &r(count & limit);\n  const Row &last(count.limit());\n  use(limit);\n}\n"),
        ("macros.cpp", "absl_nonnull", "1 2", "bool f(std::string* absl_nonnull out, int size);\nconst char* absl_nonnull g(int size);\n"),
        ("bound.cpp", "ABSL_BOUND", "1 1", "int f(const T& v ABSL_BOUND, View size ABSL_BOUND) { return v + size; }\n"),
        ("twice.c", "size", "", "int f(int size) { return g(a, size, size); }\n"),
        // Several in one call, not only the first.
        ("macro_members.rs", "size", "2 3 4 5 5 5", "fn f(job: Job, run: Run, size: u32) {\n    println!(\"{} {}\", job.at, job.size);\n    assert_eq!(run.job.size, size);\n    assert_eq!(run.job().size, [size][..size].len());\n    vec![(job.size, job.at), (a::b, a::size), Job { at: 1, size: size }];\n}\n"),
        ("typeof.c", "work", "1 1", "void f(void *work) { struct job *j = container_of(work, typeof(*j), work); }\n"),
        ("each.c", "list", "2 3", "void f(struct head list, struct job *node) {\n\tlist_for_each_entry_safe(j, next, &list, list) { g(j); }\n\tlist_for_each_entry(list, node, list) { g(node); }\n}\n"),
        ("tried.py", "shapes", "5 6 6 3", "def f(x):\n    try:\n        import shapes.box\n    except ImportError:\n        shapes = None\n    if shapes: return shapes.box\n"),
        ("type_call.py", "type", "2", "def f(self):\n    type(self).shared = True\n"),
        ("nothing.rs", "_", "", "use a::B as _;\n"),
        // `var` is of the function or the file, and not of the block.
        ("var.js", "late", "1 2 3", "if (x) { var late = 1; late = 2; }\nuse(late);\nfunction f() { use(late); { var x = 1; } }\nfunction g() { { var late = 1; } return late; }\n"),
        // The parts and the other names of an import.
        ("Import.java", "Outer", "2 3 1 4", "import a.Outer.Inner;\nimport static a.Outer.VALUE;\nimport static a.Outer.*;\nimport a.Outer.*;\nclass Import {}\n"),
        ("package-info.java", "Status", "1 2 2", "@Status.Internal\n@a.Status(of = Status.OLD)\npackage a;\n"),
        ("path.py", "model", "1 2 3 4", "import shop.model.item\nfrom shop.model import Item\nfrom .model.item import Item\nimport shop.model.item as m\n"),
        ("path.rs", "model", "1 2 3", "use shop::model::Item;\nuse shop::{model::{Item, Price}, till};\nuse model::*;\n"),
        ("path.go", "store", "3 4", "package a\nimport (\n\t\"example.org/store\"\n\tdb \"example.org/store\"\n)\n"),
        ("alias.go", "db", "2 3", "package a\nimport db \"example.org/store\"\nvar x db.Item\n"),
        ("alias.py", "np", "1 2", "import numpy as np\nnp.zeros()\n"),
        ("alias.rs", "Map", "1 2", "use std::collections::HashMap as Map;\ntype M = Map;\n"),
        ("alias.js", "st", "1 3", "import { state as st } from './a';\nimport * as all from './b';\nst(all);\n"),
        ("export.js", "state", "1 2", "export { state } from './a';\nexport { state as other } from './b';\n"),
        // TypeScript, where types and namespaces have names of their own.
        ("property.ts", "size", "2 3 4 6", "function f(size: number) {\n  g({ size });\n  const { size: a } = h;\n  return { size, a };\n}\nfunction i(o: any) { const { size } = o; return size; }\n"),
        ("var.tsx", "late", "1 2 3", "if (x) { var late = 1; late = 2; }\nuse(late);\nfunction f() { use(late); { var x = 1; } }\nfunction g() { { var late = 1; } return late; }\n"),
        ("alias.ts", "st", "1 4", "import { state as st } from './a';\nimport * as all from './b';\nimport type { T as other } from './c';\nst(all);\n"),
        ("require.ts", "st", "1 3", "import st = require('./a');\nimport other = Base.Inner;\nst();\n"),
        ("type.ts", "Shop", "1 1 2", "function f(Shop: Shop, b: Shop.Item) { return Shop; }\nfunction g(Shop: number, b: Array<Shop>) { return Shop; }\n"),
        ("space.ts", "shape", "1", "function f(shape: shape.Circle) { return shape; }\n"),
        ("error.ts", "size", "2", "function f(size: number) {\n  @@ size ##;\n}\n"),
        // C++
        ("own.cpp", "size", "3 5", "int size;\nint f(int size) {\n  struct Own { int size = 3; int g() { return size; } };\n  return size; }\nint g() { return size; }\n"),
        ("range.cpp", "items", "2", "std::vector<Item> items;\nvoid f() { for (auto items : items) { use(items); } }\n"),
        ("capture.cpp", "size", "2", "int size;\nauto f = [n = size](int size) { return n + size; };\n"),
        ("condition.cpp", "size", "4 6", "int size;\nvoid f() {\n  if (int size = g()) { h(size); }\n  h(size);\n  while (auto size = g()) { h(size); }\n  h(size);\n}\n"),
        ("scope.cpp", "size", "1 1 2 3 3", "int f(int size) { return a::size + a::b::size + size; }\nint g(int size) { return size(size); }\nint h(size::Item size) { return ::size; }\n"),
        ("init.cpp", "size", "2 3", "struct Job { int size;\n  Job(int size) : size(size) {}\n  void set(int size) { this->size = size; } };\n"),
        ("extern.cc", "total", "3 4", "int total;\nint f() {\n\textern int total;\n\treturn total;\n}\n"),
        ("field.cc", "work", "2 2 3", "struct job { int work; };\nvoid f(void *work) { struct job *j = container_of(work, struct job, work); }\nvoid g(void *work) { j->work = work; }\n"),
        ("macro.cc", "min", "2 3", "#define min(a, b) ((a) < (b) ? (a) : (b))\nint f(int a) { int min = min(a, 1); return min; }\n#undef min\n"),
        // Patterns: an assignment to one declares nothing.
        ("assigned.js", "size", "3 4 5 6", "let size = 1, b;\nfunction f(o) {\n  ({ size } = o);\n  [size, b] = o;\n  [b, { c: size }] = o;\n  return size;\n}\n"),
        ("assigned.ts", "size", "3 4 5 6", "let size = 1, b;\nfunction f(o) {\n  ({ size } = o);\n  [size, b] = o;\n  [b, { c: size }] = o;\n  return size;\n}\n"),
        ("patterns.js", "value", "", "function f({ x, ...value }) { return value; }\nconst g = ([key, value]) => value;\nconst h = ([a, { c: [value = 1] }]) => value;\nfunction i(z) { const { a: [value] } = z; return value; }\n"),
        ("patterns.ts", "value", "", "function f({ x, ...value }) { return value; }\nconst g = ([key, value]) => value;\nconst h = ([a, { c: [value = 1] }]) => value;\nfunction i(z) { const { a: [value] } = z; return value; }\n"),
        ("deep.ts", "Shape", "1 2", "type A = import('./s').Deep<Shape>;\ntype B = import('./s').Deep<Shape, C>;\n"),
        // Kotlin
        ("own.kt", "size", "2 3", "class Shop {\n  val size = size()\n  fun f() { val size = size\n    if (size > 0) { val size = size }; g(size) }\n}\n"),
        ("default.kt", "limit", "1", "fun f(limit: Int = limit) = limit\n"),
        ("loop.kt", "item", "1 2 2", "fun f() { for (item in item) { g(item) }\n  when (val item = item) { is A -> item }; try { } catch (item: E) { item }; item }\n"),
        ("called.kt", "size", "1 2 2", "fun f(size: Int) { size(size) }\nfun g(size: Int) { a.size; b { size -> size.size } }\n"),
        ("constructor.kt", "size", "1 2 3", "class Shop(size: Int) : Base(size) {\n  val a = size\n  fun f() = size\n}\n"),
        ("named.kt", "size", "1", "fun f(size: Int) = g(size = size)\n"),
        ("type.kt", "Item", "1 2", "fun f(Item: Item) = Item\nval a: (Item) -> Unit = { Item -> Item }\n"),
        ("import.kt", "it", "1", "import it.unimi.IntList\nval a = b.map { it }\n"),
        ("alias.kt", "Cost", "1 2", "import shop.Price as Cost\nval a: Cost? = null\n"),
        ("setter.kt", "text", "1", "fun f(text: String) { update { set(text) { this.a = it } } }\n"),
        ("setters.kt", "set", "1", "fun f() { update { set(text) { this.a = it } } }\n"),
        ("object.kt", "part", "2 3", "fun f() { g(object : A(b), P<K> {\n  private val own = part\n  override fun h() = part.i() }) }\n"),
        ("member.kt", "own", "2", "fun f() { g(object : A(b), P<K> { private val own = 1\n  override fun h() = own.i() }) }\n"),
        ("dollar.kt", "name", "1 2", "val a = \"\\$this\\$${name}\"\nval b = \"\\$$name\"\nval c = \"\\$name\"\n"),
        ("base.kt", "shop", "1 1 2", "fun f(shop: Int) { val a = object : shop.model.Base(shop), shop.Named { } }\nval b = shop\n"),
        ("Own.cs", "size", "2 3 7 9", "class Shop {\n  int size = 1; int Twice => size * 2;\n  int Size { get => size; }\n  int F(int size) => size;\n  void G() {\n    if (o is Shop size) { }\n    size.Close(); this.size = 2;\n  }\n  void H() { foreach (var size in size.All) { size.Go(); } }\n}\n"),
        ("Named.cs", "size", "2 3 4", "class A { void F(int size) {\n  g(size: size);\n  var a = new B { size = size };\n  var b = o is { size: 1 };\n  var c = new { size };\n} }\n"),
        ("Primary.cs", "log", "2", "class Till(ILogger log) : Base {\n  void Ring() => log.Info(1);\n}\n"),
        ("At.cs", "class", "1 2", "class A { void F() { g.@class(); } }\nclass B { int a = A.@class; }\n"),
        ("Else.cs", "Price", "4 7 10", "class A {\n#if NET\n#else\n  Price a;\n#endif\n#if NET\n  void F(Price a)\n#else\n  // Price\n  void F(Price a, string b = \"Price\")\n#endif\n  { }\n}\n"),
        ("Base.java", "shop", "1 1", "class A { void f(int shop) { class B extends shop implements shop { int a = shop; } } }\n"),
        ("label.kt", "open", "1 1", "fun a() { open { return@open } }\n"),
        ("quoted.kt", "is it, or not", "1", "fun a() { `is it, or not`() }\n"),
    ] {
        repo.write(path, text);
        let answer = if lines.is_empty() { String::new() } else { repo.same(&["refs", name, path]) };
        if repo.run(&["refs", name, path]).status.code() != Some(i32::from(lines.is_empty())) {
            wrong.push(format!("{path}: refs {name} finds something only when it must not"));
        }
        // Without the lines that the answer adds because they have the word.
        let line = |l: &str| {
            let (line, label) = l.strip_prefix(path)?.strip_prefix(':')?.split_once(": ")?;
            let other = ["macro", "code", "not parsed", "string", "comment", "text"].iter().any(|w| label.starts_with(&format!("{w}: "))) || label.starts_with("declaration [");
            (!other).then(|| line.to_string())
        };
        let found = answer.lines().filter_map(line).collect::<Vec<_>>().join(" ");
        if found != lines {
            wrong.push(format!("{path}: refs {name} shows the lines [{found}], not [{lines}]"));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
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
/// The rules of an ignore file count, whether or not another one ignores that file.
#[test]
fn an_ignored_ignore_file_counts() {
    let repo = Repo::new("rules");
    repo.write(".ignore", ".gitignore\n.rgignore\n");
    repo.write("deep/a/old.rs", "fn old_name() {}\n");
    repo.write("deep/b/old.rs", "fn old_name() {}\n");
    repo.write("deep/a/.gitignore", "");
    let mut server = Server::new(&repo);
    let mut found = |when: &str| {
        let answer = repo.same(&["symbols", "old_name"]);
        assert_eq!(repo.same(&["rg", "--sort", "path", "-l", "old_name"]).lines().count(), answer.lines().count(), "{when}");
        assert_eq!(server.call(&["symbols", "old_name"]).0.matches(": function").count(), answer.lines().count(), "{when}");
        answer.lines().count()
    };
    assert_eq!(found("at first"), 2);
    // In place, so that no directory changes.
    repo.write("deep/a/.gitignore", "old.rs\n");
    assert_eq!(found("an exclusion"), 1);
    repo.write("deep/a/.gitignore", "");
    assert_eq!(found("no exclusion"), 2);
    repo.write("deep/b/.rgignore", "old.rs\n");
    assert_eq!(found("a new file"), 1);
    fs::remove_file(repo.root.join("deep/b/.rgignore")).unwrap();
    assert_eq!(found("a deleted file"), 2);
    repo.write("deep/c/old.rs", "fn old_name() {}\n");
    repo.write("deep/c/.gitignore", "");
    assert_eq!(found("a new directory"), 3);
    repo.write("deep/c/.gitignore", "old.rs\n");
    assert_eq!(found("an exclusion there"), 2);
    fs::remove_file(repo.root.join(".ignore")).unwrap();
    repo.write("deep/b/.gitignore", "*\n");
    assert_eq!(found("one that ignores itself"), 1);
    fs::remove_file(repo.root.join("deep/b/.gitignore")).unwrap();
    assert_eq!(found("not any more"), 2);
    server.end();
}

/// Links are not followed, also where a directory was.
#[cfg(unix)]
#[test]
fn a_directory_becomes_a_link() {
    let repo = Repo::new("links");
    repo.write("src/deep/a.rs", "fn inside() {}\nfn call() { inside() }\n");
    let other = repo.base.join("other");
    fs::create_dir_all(other.join("deep")).unwrap();
    fs::write(other.join("deep/a.rs"), "fn outside() { inside() }\n").unwrap();
    let mut server = Server::new(&repo);
    let mut found = |when: &str| {
        let mut count = |args: &[&str]| {
            let answer = repo.same(args);
            assert_eq!(server.call(args).0.matches("src/deep/").count(), answer.matches("src/deep/").count(), "{when}: {args:?}");
            answer.lines().count()
        };
        [count(&["symbols", "side$"]), count(&["refs", "inside"]), count(&["rg", "--sort", "path", "-l", "side"]), count(&["find", ".", "-name", "a.rs"])]
    };
    assert_eq!(found("at first"), [1, 2, 1, 1]);
    fs::rename(repo.root.join("src"), repo.base.join("src")).unwrap();
    std::os::unix::fs::symlink(&other, repo.root.join("src")).unwrap();
    assert_eq!(found("a link"), [0, 0, 0, 0]);
    fs::remove_file(repo.root.join("src")).unwrap();
    assert_eq!(found("nothing"), [0, 0, 0, 0]);
    fs::rename(repo.base.join("src"), repo.root.join("src")).unwrap();
    assert_eq!(found("the directory again"), [1, 2, 1, 1]);
    server.end();
}

/// On a disk that ignores case, the old name still leads to the file.
#[test]
fn a_name_changes_only_its_case() {
    let repo = Repo::new("case");
    repo.write("src/Deep/B.java", "class Only { Only next; }\n");
    let mut server = Server::new(&repo);
    let mut found = |path: &str| {
        for (args, count) in [(&["refs", "Only"][..], 1), (&["symbols", "Only"], 1), (&["rg", "-l", "Only"], 1), (&["find", ".", "-name", "[Bb].java"], 1)] {
            let answer = repo.same(args);
            assert_eq!((answer.matches(path).count(), answer.matches(".java").count()), (count, count), "{args:?}: {answer}");
            assert_eq!(server.call(args).0.matches(path).count(), count, "{args:?}");
        }
    };
    found("src/Deep/B.java");
    fs::rename(repo.root.join("src/Deep/B.java"), repo.root.join("src/Deep/b.java")).unwrap();
    found("src/Deep/b.java");
    fs::rename(repo.root.join("src/Deep"), repo.root.join("src/deep")).unwrap();
    found("src/deep/b.java");
}

/// To open a pipe would wait for ever.
#[cfg(unix)]
#[test]
fn only_regular_files_are_read() {
    let repo = Repo::new("pipes");
    let pipe = |path: &str| {
        fs::create_dir_all(repo.root.join(path).parent().unwrap()).unwrap();
        assert!(Command::new("mkfifo").arg(repo.root.join(path)).status().unwrap().success());
    };
    pipe("java/shop/Pipe.java");
    pipe("go/go.mod");
    pipe("rust/Cargo.toml");
    repo.write("go/a.go", "package a\n");
    repo.write("rust/src/a.rs", "fn a() {}\n");
    repo.write("java/shop/Later.java", "class Later {}\n");
    let _socket = std::os::unix::net::UnixListener::bind(repo.root.join("c/socket.c")).unwrap();
    // Ends a command that waits.
    let ends = |args: &[&str], disk: bool| {
        let mut c = repo.command("");
        if disk {
            c.env("REDVIG_NO_INDEX", "1");
        }
        let mut child = c.args(args).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        for _ in 0..600 {
            if child.try_wait().unwrap().is_some() {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        child.kill().unwrap();
        child.wait().unwrap();
        false
    };
    let check = |when: &str| {
        for args in [&["refs", "Later"][..], &["package"], &["rg", "Later"], &["grep", "-r", "Later", "."], &["outline", "java/shop/Pipe.java"], &["find", "."]] {
            assert!(ends(args, false) && ends(args, true), "{when}: {args:?} waits");
        }
        repo.same(&["find", "."]);
        repo.same(&["find", ".", "-type", "f"]);
        repo.same(&["rg", "--sort", "path", "Later"]);
        repo.same(&["symbols", "Later"])
    };
    assert_eq!(check("at first").lines().count(), 1);
    fs::remove_file(repo.root.join("java/shop/Later.java")).unwrap();
    pipe("java/shop/Later.java");
    assert_eq!(check("a file became a pipe").lines().count(), 0);
    fs::remove_file(repo.root.join("java/shop/Pipe.java")).unwrap();
    repo.write("java/shop/Pipe.java", "class Later {}\n");
    assert_eq!(check("a pipe became a file").lines().count(), 1);
    let mut server = Server::new(&repo);
    assert_eq!(server.call(&["symbols", "Later"]).0.lines().count(), 1);
}

/// Names in unusual places are declarations too.
#[test]
fn code_is_found_by_its_shape() {
    let repo = Repo::new("code");
    repo.write("c/alloc.c", "int f(void)\n{\n\tp = kmalloc(size,\n\t\t/* now */ GFP_ATOMIC);\n\tq = kmalloc(size, GFP_KERNEL);\n}\n");
    repo.write("c/big.c", &format!("int f(void) {{ kmalloc(1, GFP_ATOMIC); }}\n{}", "int a;\n".repeat(400_000)));
    // It has the words and not their order, so nothing is said of it.
    repo.write("c/words.c", &format!("int kmalloc, GFP_ATOMIC;\n{}", "int a;\n".repeat(400_000)));
    repo.write("c/nul.c", "char *a = \"\0\"; int f(void) { kmalloc(1, GFP_ATOMIC); }\n");
    repo.write("web/a.ts", "a.close();\nif (b.c.close()) { }\n");
    repo.write("notes.txt", "kmalloc(1, GFP_ATOMIC); a.close();\n");
    repo.write("out/b.c", "int f(void) { kmalloc(1, GFP_ATOMIC); }\n");
    let atomic = ["code", "kmalloc($SIZE, GFP_ATOMIC)"];
    assert_eq!(repo.same(&atomic), "c/alloc.c:3: p = kmalloc(size, /* now */ GFP_ATOMIC);\n");
    let errors = String::from_utf8(repo.run(&atomic).stderr).unwrap();
    assert!(errors.contains("2 files with these words were not read as code"), "{errors}");
    assert_eq!(repo.same(&["code", "$X.close()"]), "web/a.ts:1: a.close();\nweb/a.ts:2: if (b.c.close()) { }\n");
    assert_eq!(repo.same(&["code", "-t", "ts", "-l", "$X.close()"]), "web/a.ts\n");
    assert_eq!(repo.same(&["code", "-g", "*.c", "kmalloc($$$)", "c"]).lines().count(), 2);
    assert_eq!(repo.same(&["code", "kmalloc($$$, GFP_KERNEL)", "c/alloc.c"]), "c/alloc.c:5: q = kmalloc(size, GFP_KERNEL);\n");
    // A file of the index, one that changed, and one that is new.
    repo.write("c/alloc.c", "int f(void) { kfree(kmalloc(2, GFP_ATOMIC)); }\n");
    repo.write("c/new.c", "int g(void) { kmalloc(3, GFP_ATOMIC); }\n");
    assert_eq!(repo.same(&atomic), "c/alloc.c:1: int f(void) { kfree(kmalloc(2, GFP_ATOMIC)); }\nc/new.c:1: int g(void) { kmalloc(3, GFP_ATOMIC); }\n");
    let hint = repo.run(&["code", "int f(void) {"]);
    assert!(String::from_utf8_lossy(&hint.stderr).contains("a { without its partner"), "{hint:?}");
    let mut server = Server::new(&repo);
    assert!(server.call(&atomic).0.starts_with(&repo.same(&atomic)));
    assert_eq!(server.call(&["code", "kmalloc(9)"]).1, false);
    for (args, code) in [(&["code", "kmalloc(9)"][..], 1), (&["code", "$X"], 2), (&["code"], 2), (&["code", "f($$$)", "absent"], 2), (&["code", "-t", "basic", "f()"], 2), (&["code", "--json", "f()"], 2)] {
        assert_eq!(repo.run(args).status.code(), Some(code), "{args:?}");
    }
}

#[test]
fn deep_names_are_declared() {
    let repo = Repo::new("deep");
    let text = "const { des, tr: [uc, { v: deep = 1 }], ...rest } = z;\n";
    repo.write("deep/a.js", text);
    repo.write("deep/a.ts", &format!("{text}enum E {{ 'B-c' = 1, 'D' }}\nnamespace N.M.K {{ export const inner = 1; }}\n"));
    assert_eq!(names(&repo.same(&["symbols", "", "deep/a.js"])), ["des", "uc", "deep", "rest"]);
    let ts = ["des", "uc", "deep", "rest", "E", "E.B-c", "E.D", "N", "M", "K", "K.inner"];
    assert_eq!(names(&repo.same(&["symbols", "", "deep/a.ts"])), ts);
    repo.write("deep/a.cpp", "class SHOP_API_ [[nodiscard]] Shop : public Base {\n  int size_;\n  friend int limit = 1;\n};\n");
    assert_eq!(names(&repo.same(&["symbols", "", "deep/a.cpp"])), ["Shop", "Shop.size_", "Shop.limit"]);
    // No macro of a parameter, although it stands behind two words.
    repo.write("deep/b.cpp", "enum class Level {\n  // The first one\n  LEVEL_ONE,\n  LEVEL_TWO, };\n");
    assert_eq!(names(&repo.same(&["symbols", "", "deep/b.cpp"])), ["Level", "Level.LEVEL_ONE", "Level.LEVEL_TWO"]);
}

/// As in `rg -t`.
#[test]
fn a_language_has_short_names() {
    let repo = Repo::new("types");
    for (path, text, names) in [
        ("a.ts", "class Shop {}", &["ts", "tsx", "typescript"][..]),
        ("b.js", "class Shop {}", &["js", "jsx", "javascript"]),
        ("c.py", "class Shop: pass", &["py", "python"]),
        ("d.rs", "struct Shop;", &["rs", "rust"]),
        ("e.go", "package a\ntype Shop struct{}", &["go", "golang"]),
        ("F.java", "class Shop {}", &["java"]),
        ("g.c", "struct Shop { int a; };", &["c"]),
        ("h.cpp", "class Shop {};", &["cpp", "c++"]),
    ] {
        repo.write(&format!("types/{path}"), &format!("{text}\n"));
        for name in names {
            let found = repo.same(&["symbols", "-t", name, "^Shop$", "types"]);
            assert!(found.starts_with(&format!("types/{path}:")) && found.lines().count() == 1, "{name}: {found}");
        }
    }
    let unknown = repo.run(&["refs", "-t", "cobol", "Shop"]);
    let message = String::from_utf8(unknown.stderr).unwrap();
    assert!(message.contains("unknown language cobol; known are java, c, go (golang), python (py), javascript (js, jsx)"), "{message}");
}

/// Where a name is in the table does not matter.
#[test]
fn a_regex_sees_one_name() {
    let repo = Repo::new("anchors");
    repo.write("a.py", "class Alpha: pass\n");
    repo.write("z.py", "class Zebra: pass\n");
    repo.ok(&["symbols", "Alpha"]);
    let patterns = [r"\AZebra", r"Zebra\z", r"\AAlpha\z", r"(?-m)^Zebra$", r"(?-m:^Al)pha", r"\A(?:Zeb|Alp)", r"(?x) \A Zebra"];
    let ask = || patterns.map(|p| names(&repo.same(&["symbols", p])).len());
    assert_eq!(ask(), [1, 1, 1, 1, 1, 2, 1]);
    repo.write("z.py", "# Changed.\nclass Zebra: pass\n");
    assert_eq!(ask(), [1, 1, 1, 1, 1, 2, 1]);
    let mut server = Server::new(&repo);
    assert_eq!(server.call(&["symbols", r"\AZebra"]), (repo.ok(&["symbols", r"\AZebra"]), false));
    server.end();
}

#[test]
fn a_column_is_in_its_line() {
    let repo = Repo::new("columns");
    repo.write("a.py", "#\ndef target(): pass\n\ndef last(): pass");
    repo.write("crlf.py", "#\r\ndef target(): pass\r\n");
    for command in ["def", "refs"] {
        for place in ["a.py:1:7", "a.py:1:2", "a.py:3:1", "a.py:3:5", "a.py:4:99", "a.py:1:18446744073709551615", "crlf.py:1:2", "crlf.py:1:8"] {
            let o = repo.run(&[command, place]);
            assert_eq!(o.status.code(), Some(2), "{command} {place}: {o:?}");
        }
    }
    for place in ["a.py:2:5", "a.py:4:5", "crlf.py:2:5"] {
        assert!(repo.same(&["def", place]).contains("def "), "{place}");
    }
    let mut server = Server::new(&repo);
    assert!(server.call(&["def", "a.py:1:7"]).1);
    server.end();
}

/// The module `src` of a crate is not its directory `src`.
#[test]
fn a_rust_module_can_be_named_src() {
    let repo = Repo::new("src");
    repo.write("demo/Cargo.toml", "[package]\nname = \"demo\"\n");
    repo.write("demo/src/lib.rs", "pub mod api;\npub mod src;\n");
    repo.write("demo/src/api.rs", "pub struct Thing;\n");
    repo.write("demo/src/src.rs", "use crate::api::Thing;\npub fn take(_: Thing) {}\n");
    repo.write("demo/src/src/api.rs", "pub struct Thing;\n");
    repo.write("demo/src/a/src/b.rs", "use crate::api::Thing;\npub fn give() -> Thing {}\n");
    repo.write("src/Cargo.toml", "[package]\nname = \"src\"\n");
    repo.write("src/src/api.rs", "pub struct Other;\n");
    repo.write("src/src/lib.rs", "use crate::api::Other;\npub fn take(_: Other) {}\n");
    // Without a `Cargo.toml`, the directory `src` is the crate.
    repo.write("plain/src/api.rs", "pub struct Plain;\n");
    repo.write("plain/src/a.rs", "use crate::api::Plain;\npub fn take(_: Plain) {}\n");
    for (file, name, found) in [
        ("demo/src/src.rs", "Thing", "demo/src/api.rs"),
        ("demo/src/a/src/b.rs", "Thing", "demo/src/api.rs"),
        ("src/src/lib.rs", "Other", "src/src/api.rs"),
        ("plain/src/a.rs", "Plain", "plain/src/api.rs"),
    ] {
        let answer = repo.same(&["def", &repo.place(file, name)]);
        let imported: Vec<_> = answer.lines().filter(|l| l.ends_with("[imported]")).collect();
        assert!(imported.len() == 1 && imported[0].starts_with(found), "{file}: {answer}");
    }
}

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

/// After an update an agent may still run the old redvig: each version keeps its symbols.
#[test]
fn another_version_keeps_its_symbols() {
    let repo = Repo::new("versions");
    repo.all_same();
    let ours = repo.symbol_files();
    let id = |p: &Path| p.file_name().unwrap().to_str().unwrap().split('.').next().unwrap().to_string();
    // The names of 0.13 and before, and those of now with another fingerprint.
    let others = |ours: &[PathBuf]| ours.iter().flat_map(|p| ["", ".0123456789abcdef"].map(|f| p.with_file_name(format!("{}{f}.symbols", id(p))))).collect::<Vec<_>>();
    let theirs = others(&ours);
    theirs.iter().for_each(|p| fs::write(p, "of another version").unwrap());
    let there = |files: &[PathBuf]| files.iter().filter(|p| p.exists()).count();
    let modified = |files: &[PathBuf]| files.iter().map(|p| fs::metadata(p).unwrap().modified().unwrap()).collect::<Vec<_>>();
    let before = modified(&ours);
    repo.all_same();
    // Neither reads, writes, nor deletes what is of the other.
    assert_eq!((modified(&ours), there(&theirs)), (before, theirs.len()));
    for p in &ours {
        fs::remove_file(p).unwrap();
    }
    repo.all_same();
    assert_eq!((there(&ours), there(&theirs)), (ours.len(), theirs.len()));

    // Old ones go when symbols are written.
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(4 * 24 * 3600);
    for p in &theirs {
        fs::File::options().write(true).open(p).unwrap().set_modified(old).unwrap();
    }
    repo.all_same();
    assert_eq!(there(&theirs), theirs.len());
    fs::remove_file(&ours[0]).unwrap();
    repo.all_same();
    assert_eq!((there(&ours), there(&theirs)), (ours.len(), 0));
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
    let mut server = Server::new(&repo);
    let mut call = |args: &[&str]| server.call(args);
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
    server.end();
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
    assert_eq!(repo.same(&["refs", "-p", "plan_test", "Run"]).lines().filter(|l| !l.contains(": declaration [")).count(), 2);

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
    // The declarations of a module: `.d.mts` belongs to `.mjs`, and `.d.cts` to `.cjs`.
    for (types, code) in [("d.mts", "mjs"), ("d.cts", "cjs"), ("d.ts", "js")] {
        repo.write(&format!("js/ui/src/defs/tax.{types}"), "export type Tax = number;\n");
        repo.write("js/app/tax.ts", &format!("import {{ Tax }} from '@shop/ui/lib/defs/tax.{code}';\nlet t: Tax;\n"));
        repo.write("js/app/other.ts", "export type Tax = string;\n");
        assert_eq!(tags(&repo.place("js/app/tax.ts", "Tax;")), ["[imported]", "[same package]"], "{types}");
        std::fs::remove_file(repo.root.join(format!("js/ui/src/defs/tax.{types}"))).unwrap();
    }
    std::fs::remove_file(repo.root.join("js/app/tax.ts")).unwrap();
    std::fs::remove_file(repo.root.join("js/app/other.ts")).unwrap();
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

#[test]
fn refs_counts_each_use_once_in_the_files_asked_for() {
    let repo = Repo::new("kinds");
    repo.write("src/q.c", "void work_one(void) {}\nvoid work_two(void) {}\nvoid run(void) { work_one(); work_two(); }\nvoid (*first)(void) = work_one;\nvoid (*second)(void) = work_two;\n// work_one\n");
    repo.write("src/q_test.c", "void test(void) { work_one(); }\n");
    repo.write("elsewhere/q.c", "void (*outside)(void) = work_one;\n");
    let answer = repo.same(&["refs", "work_one", "-k", "call", "--no-tests", "src"]);
    assert!(answer.contains("1 in tests left out; 1 use of another kind left out (1 other); 1 other line has the word (1 comment)"), "{answer}");
    assert_eq!(answer.lines().count(), 2);
    for pattern in [&["-e", "^work_(one|two)$"][..], &["--camel", "w"]] {
        let out = repo.same(&[&["refs", "-k", "call", "--no-tests"], pattern, &["src"]].concat());
        assert!(out.starts_with("2 uses of 2 names") && out.contains("2 uses of other kinds left out (2 other)"), "{out}");
        assert_eq!(out.lines().count(), 3);
    }
    let all = repo.same(&["refs", "work_two", "-k", "call,other"]);
    assert!(all.contains("finds no other line") && !all.contains("left out"), "{all}");
    // Lines of the files left out have the word too: the answer must not say that rg finds none.
    repo.write("src/more_test.c", "// work_two\n");
    let whole = repo.same(&["refs", "work_two"]);
    assert!(whole.contains("1 other line has the word (1 comment), and rg -w work_two finds no more\n"), "{whole}");
    for filter in [&["--no-tests"][..], &["-g", "!*_test.c"]] {
        let left = repo.same(&[&["refs", "work_two"], filter].concat());
        assert!(left.contains("; rg -w work_two finds no other line in the files that are left\n"), "{left}");
        let left = repo.same(&[&["refs", "work_one"], filter].concat());
        assert!(left.contains("and rg -w work_one finds no more in the files that are left\n"), "{left}");
    }
    let none = repo.run(&["refs", "work_two", "-k", "type"]);
    assert_eq!(none.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&none.stderr).contains("(1 call, 1 other)"));
}

#[test]
fn several_names_share_the_paths_and_any_answer_counts() {
    let repo = Repo::new("several");
    repo.write("src/one.py", "def alpha(): pass\ndef beta(): pass\nalpha()\nbeta()\n");
    repo.write("other.py", "def alpha(): pass\nalpha()\n");
    repo.write("beta", "");
    for command in ["refs", "def"] {
        let one = repo.same(&[command, "alpha", "src"]);
        let two = repo.same(&[command, "beta", "src"]);
        assert!(!one.is_empty() && !two.is_empty() && !one.lines().any(|l| l.starts_with("other.py") && !l.contains(": declaration [")));
        assert_eq!(repo.same(&[command, "beta", "alpha", "src"]), format!("{two}{one}"));
        let mixed = repo.run(&[command, "Absent", "alpha", "src"]);
        assert!(mixed.status.success());
        assert_eq!(mixed.stdout, one.as_bytes());
        assert!(String::from_utf8_lossy(&mixed.stderr).contains("Absent"));
        assert_eq!(repo.run(&[command, "Absent", "Missing"]).status.code(), Some(1));
        assert_eq!(repo.run(&[command, "alpha", "beta"]).status.code(), Some(1));
        for glob in [["-g", "src/**"], ["-g", "!other.py"], ["--glob", "one.*"]] {
            let same = repo.same(&[&[command, "alpha"], &glob[..]].concat());
            assert_eq!(same.replace(" in the files that are left", ""), one, "{command} {glob:?}");
        }
        assert_eq!(repo.same(&[command, "-g", "!other.py", "alpha"]).replace(" in the files that are left", ""), one);
        let none = repo.run(&[command, "alpha", "-g", "*.java"]);
        assert_eq!(none.status.code(), Some(1));
        let mistake = repo.run(&[command, "alpha", "scr/one.py"]);
        assert_eq!((mistake.status.code(), mistake.stdout.len()), (Some(2), 0));
    }
    let none = repo.run(&["refs", "alpha", "-g", "*.java"]);
    assert!(String::from_utf8_lossy(&none.stderr).contains("the whole repository has 2"));
    assert!(repo.same(&["refs", "--glob", "a?pha"]).starts_with("2 uses of 1 name"));
    assert_eq!(repo.same(&["refs", "alpha", "-n"]), repo.same(&["refs", "alpha"]));
    assert_eq!(repo.same(&["symbols", "alpha", "-n"]), repo.same(&["symbols", "alpha"]));
}

#[test]
fn a_kind_in_place_of_a_language_is_a_kind() {
    let repo = Repo::new("agent-options");
    repo.write("a.go", "package a\ntype Shop struct{}\nfunc (s Shop) OpenShop() {}\nfunc CloseShop() {}\n");
    for (kind, count) in [("struct", 1), ("method", 1), ("function", 1), ("func", 2)] {
        let answer = repo.same(&["symbols", "Shop", "-k", kind]);
        assert_eq!(answer.lines().count(), count, "{kind}: {answer}");
        if kind != "func" {
            assert_eq!(repo.same(&["symbols", "Shop", "-t", kind]), answer);
        }
    }
    assert_eq!(repo.same(&["symbols", "Shop", "-t", " Go"]).lines().count(), 3);
    repo.write("main/One.java", "package shared; class One {}\n");
    repo.write("test/Two.java", "package shared; import some.Thing; class Two {}\n");
    assert_eq!(repo.same(&["package", "shared", "main"]), "shared: 1 file\nmain/One.java: 1 declaration\n");
}

#[test]
fn outline_from_the_index_is_that_of_the_file() {
    let repo = Repo::new("outline-stored");
    let files = [
        ("a.go", "package shop\n\ntype Till struct {\n\tsum int\n}\n\nfunc (t *Till) Ring(n int) {\n\tt.sum += n\n}\n"),
        ("b.cpp", "namespace acme {\nclass Till { void ring(); int sum; };\nvoid Till::ring() { sum = 1; }\n}\nvoid acme::Till::ring() {}\n"),
        ("C.java", "package org.acme;\n\n@Deprecated\nclass C {\n  @Override\n  public String toString() {\n    return \"\";\n  }\n}\n"),
        ("d.kt", "package org.acme\n\nclass D(val x: Int) {\n  fun twice() = x * 2\n}\n"),
        ("broken.c", "int one(void) { return 1; }\nint two(void) { if ( }\n"),
    ];
    for (name, text) in files {
        repo.write(name, text);
    }
    let cold: Vec<String> = files.iter().map(|(name, _)| repo.same(&["outline", name])).collect();
    // Builds the symbols.
    repo.same(&["refs", "ring"]);
    for ((name, text), cold) in files.iter().zip(&cold) {
        assert_eq!(&repo.same(&["outline", name]), cold, "{name}");
        // An edit counts at once, also one that keeps the size, and so does its end.
        repo.write(name, &text.replace("ill", "oll").replace("twice", "thrice").replace("one", "uno").replace("toString", "hashCode"));
        let edited = repo.same(&["outline", name]);
        assert_ne!(&edited, cold, "{name}");
        repo.write(name, text);
        assert_eq!(&repo.same(&["outline", name]), cold, "{name}");
    }
    assert!(cold[1].contains("ring") && cold[0].contains("Ring"));
    assert!(repo.same(&["outline", "C.java:3"]).contains("class C"));
}

#[test]
fn uses_have_the_number_of_their_declaration() {
    let repo = Repo::new("numbered");
    repo.write("web/strings.ts", "export function prefix(a: string) { return a; }\n");
    repo.write("web/arrays.ts", "export function prefix(a: string[]) { return a; }\nprefix([]);\n");
    repo.write("web/named.ts", "import { prefix } from './strings';\nprefix('');\n");
    repo.write("web/module.ts", "import * as arrays from './arrays.js';\narrays.prefix([]);\nother.prefix([]);\n");
    repo.write("web/elsewhere.ts", "import { prefix } from 'library';\nprefix('');\n");
    let answer = repo.same(&["refs", "prefix", "-k", "call"]);
    let numbers = |answer: &str| -> Vec<String> {
        let line = |l: &str| l.split(": ").take(2).collect::<Vec<_>>().join(": ").split(" in ").next().unwrap().to_owned();
        answer.lines().skip(1).filter(|l| !l.contains(": code: ")).map(line).collect()
    };
    let expected = [
        "web/arrays.ts:1: declaration [1]", "web/strings.ts:1: declaration [2]", "web/arrays.ts:2: call [1]", "web/elsewhere.ts:2: call",
        "web/module.ts:2: call [1]", "web/module.ts:3: call", "web/named.ts:2: call [2]",
    ];
    assert_eq!(numbers(&answer), expected, "{answer}");
    assert!(answer.contains("2 declarations have it, and the number of its own stands at 3 of the uses"), "{answer}");

    repo.write("a/Help.java", "package a;\nclass Help { static void shut() {} }\n");
    repo.write("b/Help.java", "package b;\npublic class Help { public static void shut() {} }\n");
    repo.write("a/Near.java", "package a;\nclass Near { void f() { Help.shut(); } }\n");
    repo.write("a/Far.java", "package a;\nimport b.Help;\nclass Far { void f(Door door) { Help.shut(); door.shut(); } }\n");
    repo.write("a/Foreign.java", "package a;\nimport other.Help;\nclass Foreign { void f() { Help.shut(); } }\n");
    let answer = repo.same(&["refs", "shut", "-k", "call"]);
    let expected = ["a/Help.java:2: declaration [1]", "b/Help.java:2: declaration [2]", "a/Far.java:3: call [2]", "a/Far.java:3: call", "a/Foreign.java:3: call", "a/Near.java:2: call [1]"];
    assert_eq!(numbers(&answer), expected, "{answer}");
}

/// Macros of the Linux kernel, which are no part of the language C.
#[test]
fn the_kernel_declares_functions_with_macros() {
    let repo = Repo::new("kernel-macros");
    repo.write("core.c", "struct ops { void (*tick)(void); };\nstatic void __sched notrace tick(int mode)\n{\n\tint cpu;\n\tfor_each_node(cpu)\n\t\tdrop(cpu);\n\tif (mode)\n\t\treturn;\n#ifdef DEBUG\n\tdrop(1);\n#endif\n}\nvoid drop(int cpu)\n{\n}\nSYSCALL_DEFINE2(shut, int, fd, unsigned long, how)\n{\n\tdrop(fd);\n\treturn 0;\n}\n");
    repo.write("core.h", "void tick(int mode);\nlong sys_shut(int fd, unsigned long how);\n");
    let lines = |args: &[&str]| repo.same(args).lines().map(str::to_owned).collect::<Vec<_>>();
    // The function, its prototype, and then the field.
    assert_eq!(lines(&["def", "tick"])[1..], [
        "core.c:2: function tick: static void __sched notrace tick(int mode)", "core.h:1: function tick: void tick(int mode);", "core.c:1: field ops.tick: void (*tick)(void);",
    ]);
    assert_eq!(lines(&["symbols", "^(drop|__sched|notrace|DEBUG|if)$"]), ["core.c:13: function drop: void drop(int cpu)"]);
    let uses = lines(&["refs", "drop", "-k", "call"]);
    assert!(uses[0].starts_with("3 uses of the name drop; 1 declaration has it"), "{uses:?}");
    assert_eq!(uses[1..].iter().map(|l| l.split(" (").next().unwrap()).collect::<Vec<_>>(), ["core.c:6: call in tick", "core.c:10: call in tick", "core.c:18: call in shut"]);
    assert_eq!(lines(&["def", "shut"])[1..], ["core.c:16: function shut: SYSCALL_DEFINE2(shut, int, fd, unsigned long, how)"]);
    assert_eq!(lines(&["def", "sys_shut"]).len(), 3);
}

/// A word that is in too many lines is only counted, also when a filter leaves few of them.
#[test]
fn refs_print_no_line_that_was_not_read() {
    let repo = Repo::new("many-other-lines");
    repo.write("a.rs", "pub fn plenty() {}\nfn f() { plenty(); }\n");
    repo.write("notes.txt", &"plenty of words\n".repeat(400));
    repo.write("b.rs", "macro_rules! m { () => { plenty } }\n");
    let answer = repo.same(&["refs", "plenty", "-k", "call"]);
    assert!(answer.contains("not shown: rg -nw plenty") && !answer.contains(":0:"), "{answer}");
}

/// `-k call` does not ask for a field of this name.
#[test]
fn a_kind_of_use_leaves_out_what_it_cannot_mean() {
    let repo = Repo::new("numbered-by-kind");
    repo.write("a.rs", "pub struct Table { tally: usize }\npub struct Book;\nimpl Book { pub fn tally(&self) -> usize { 1 } }\nfn f(b: &Book, t: &Table) -> usize { b.tally() + t.tally }\n");
    let head = |args: &[&str]| repo.same(args).lines().next().unwrap().to_owned();
    let answer = head(&["refs", "tally", "-k", "call"]);
    assert!(answer.starts_with("1 use of the name tally; 1 declaration has it, besides 1 that cannot be called;"), "{answer}");
    assert!(head(&["refs", "tally"]).starts_with("2 uses of the name tally; 2 declarations have it"));
    repo.write("B.java", "class Tally {}\nclass B { void Tally() {} Tally t; }\n");
    let answer = head(&["refs", "Tally", "-k", "type"]);
    assert!(answer.starts_with("1 use of the name Tally; 1 declaration has it, besides 1 that is no type;"), "{answer}");
}

/// A number that is wrong is worse than none.
#[test]
fn a_use_has_no_number_where_its_scope_leaves_a_doubt() {
    let repo = Repo::new("numbered-by-scope");
    let check = |name: &str, expected: &[&str]| {
        let answer = repo.same(&["refs", name]);
        let line = |l: &str| l.split(": ").take(2).collect::<Vec<_>>().join(": ").split(" (").next().unwrap().to_owned();
        let uses: Vec<String> = answer.lines().skip(1).filter(|l| !l.contains(": declaration [")).map(line).collect();
        assert_eq!(uses, expected, "{answer}");
    };
    repo.write("b/Base.java", "package b;\npublic class Base {\n  public void close() {}\n  public void close(int n) {}\n  public static void unlock() {}\n  public static class Entry {}\n}\n");
    // `Main` inherits `close`, and `Helper` has nothing to do with it. The number of arguments tells the overload.
    repo.write("a/Main.java", "package a;\nimport b.Base;\npublic class Main extends Base {\n  void stop() { close(); }\n}\nclass Helper {\n  void close() {}\n  void end() { close(); }\n  class Inner { void f() { close(); } }\n  class Heir extends Base { void f() { close(); } }\n  Base g() { return new Base() { void f() { close(); } }; }\n  Runnable h() { return () -> close(); }\n}\n");
    repo.write("a/Over.java", "package a;\nclass Over extends b.Base {\n  public void close() {}\n  void f() { close(1); }\n}\n");
    check("close", &[
        "a/Main.java:4: call [3] in Main.stop", "a/Main.java:8: call [1] in Helper.end", "a/Main.java:9: call [1] in Helper.Inner.f",
        "a/Main.java:10: call [3] in Helper.Heir.f", "a/Main.java:11: call [3] in Helper.g.f", "a/Main.java:12: call [1] in Helper.h", "a/Over.java:4: call [4] in Over.f",
    ]);
    // An inherited nested type hides the one of the package. The header of a type is outside of it.
    repo.write("a/Entry.java", "package a;\nclass Entry {}\n");
    repo.write("a/Uses.java", "package a;\nclass Uses extends b.Base { Entry e; }\nclass Plain { Entry e; }\nclass Below extends Entry {}\n");
    check("Entry", &["a/Uses.java:2: type in Uses.e", "a/Uses.java:3: type [1] in Plain.e", "a/Uses.java:4: inherit [1] in Below"]);
    // `Shop.unlock()` is the one of `Base`: that of `Shop` has a parameter.
    repo.write("a/Shop.java", "package a;\nclass Shop extends b.Base { static void unlock(int n) {} }\nclass Buyer { void f() { Shop.unlock(); } }\n");
    check("unlock", &["a/Shop.java:3: call [2] in Buyer.f"]);
    // In Python, a name alone is never a method.
    repo.write("py/file.py", "class File:\n    def load(self): pass\n\ndef f(p):\n    return load(p)\n");
    repo.write("py/plain.py", "class Other:\n    def load(self):\n        return load(1)\n\ndef load(p): pass\n");
    check("load", &["py/file.py:5: call in f", "py/plain.py:3: call [3] in Other.load"]);
    // The receiver of a lambda and of an extension comes first in Kotlin.
    repo.write("kt/Room.kt", "package kt\nclass Door { fun shut() {} }\nclass Room {\n  fun shut() {}\n  fun f(d: Door) { with(d) { shut() } }\n  fun Door.g() { shut() }\n  fun h() { shut() }\n}\n");
    check("shut", &["kt/Room.kt:5: call in Room.f", "kt/Room.kt:6: call in Room.g", "kt/Room.kt:7: call [2] in Room.h"]);
}

/// The numbers of the uses, as `FILE:LINE: call [2] in f`.
fn numbers(repo: &Repo, args: &[&str]) -> Vec<String> {
    let answer = repo.same(args);
    let line = |l: &str| l.split(": ").take(2).collect::<Vec<_>>().join(": ").split(" (").next().unwrap().to_owned();
    answer.lines().filter(|l| l.split(": ").nth(1).is_some_and(|k| k.contains(" in ")) && !l.contains("declaration [")).map(line).collect()
}

#[test]
fn the_name_of_a_field_is_not_the_function_of_that_name() {
    let repo = Repo::new("numbered-fields");
    repo.write("a.rs", "struct Info { exact: Option<u32> }\nfn exact() -> u32 { 1 }\nfn f() -> Info {\n    Info { // c\n        exact: None }\n}\nfn g(i: Info) {\n    let Info { exact } = i;\n}\nfn h() -> Info {\n    Info { exact: Some(\n        exact()) }\n}\nstruct Other { inner: Info }\nfn k() -> Other {\n    Other { inner: Info { exact: None } }\n}\n");
    assert_eq!(numbers(&repo, &["refs", "exact"]), ["a.rs:5: other [1] in f", "a.rs:8: other [1] in g", "a.rs:11: other [1] in h", "a.rs:12: call [2] in h", "a.rs:16: other [1] in k"]);
    repo.write("b.go", "package p\ntype Conf struct { Size int }\nfunc Size() int { return 1 }\nfunc f() Conf {\n\treturn Conf{Size:\n\t\tSize()}\n}\nfunc g() map[string]int {\n\treturn []Conf{{Size: 1}}\n}\n");
    assert_eq!(numbers(&repo, &["refs", "Size"]), ["b.go:5: other [1] in f", "b.go:6: call [2] in f", "b.go:9: other in g"]);
    // The short form is a use of the function, but not where it takes the field out of an object.
    repo.write("d.ts", "export function colour() { return 1 }\nexport interface Paint { colour: number }\nexport function f() { return { colour: 2 } }\nexport function g() { return { colour } }\nexport function h(p: Paint) { const { colour } = p; }\n");
    assert_eq!(numbers(&repo, &["refs", "colour"]), ["d.ts:3: other in f", "d.ts:4: other [1] in g", "d.ts:5: other in h"]);
    repo.write("e.py", "def width(): return 1\ndef draw(width=0): pass\ndef f(): return draw(width=2)\n");
    repo.write("g.py", "def width(): return 2\n");
    assert_eq!(numbers(&repo, &["refs", "width"]), ["e.py:3: other in f"]);
    repo.write("F.cs", "class A {\n  int Speed() { return 1; }\n  void Go(int Speed) {}\n  void F() { Go(Speed: 1); }\n  void G() { new B { Speed = 1 }; }\n}\nclass B { public int Speed; }\n");
    assert_eq!(numbers(&repo, &["refs", "Speed"]), ["F.cs:4: other in A.F", "F.cs:5: other in A.G"]);
    repo.write("g.c", "struct ops { int (*reset)(void); };\nstatic int reset(void) { return 1; }\nstruct ops o = { .reset =\n  reset };\n");
    assert_eq!(numbers(&repo, &["refs", "reset"]), ["g.c:3: other in o", "g.c:4: other [2] in o"]);
}

#[test]
fn a_member_of_java_has_the_number_of_its_type() {
    let repo = Repo::new("numbered-by-type");
    repo.write("m/Session.java", "package m;\npublic interface Session extends AutoCloseable { Realms realms(); <T> T any(); }\n");
    repo.write("m/Realms.java", "package m;\npublic interface Realms { Realm byName(String name); Realm byName(String name, int n); }\n");
    repo.write("m/Realm.java", "package m;\npublic interface Realm extends Roles { String title(); }\n");
    repo.write("m/Roles.java", "package m;\npublic interface Roles { void grant(String role); }\n");
    repo.write("m/Jpa.java", "package m;\npublic class Jpa implements Realms {\n  public Realm byName(String name) { return null; }\n  public Realm byName(String name, int n) { return null; }\n}\n");
    repo.write("m/Task.java", "package m;\npublic interface Task { void run(Session s); }\n");
    repo.write("o/Other.java", "package o;\npublic class Other { public String byName(String name) { return name; } public void grant(String r) {} }\n");
    let uses = [
        "package a;", "import m.*;", "import o.Other;", "import java.util.function.Consumer;", "class Uses {",
        "  Session session; Other[] others;",
        "  static void with(Task t) {} static void each(Consumer<Session> c) {}",
        "  void field() { session.realms().byName(\"a\"); }",
        "  void local(Other o) { var r = this.session.realms(); r.byName(\"a\"); o.byName(\"a\"); }",
        "  void lambda() { with(s -> s.realms().byName(\"a\")); each(s -> s.realms().byName(\"a\")); }",
        "  void two(Jpa jpa) { jpa.byName(\"a\", 1); others[0].byName(\"a\"); }",
        "  void doubt(java.util.List<Realms> all) { all.get(0).byName(\"a\"); session.any().byName(\"a\"); }",
        "  void hidden(Realms session) { new Object() { Other session; void f() { session.byName(\"a\"); } }; }",
        "  void grants(Realm realm, Other o) { realm.grant(\"a\"); o.grant(\"a\"); }",
        "}",
    ];
    repo.write("a/Uses.java", &uses.join("\n"));
    // [1] and [2] Jpa, [3] and [4] Realms, [5] Other
    let u = |line: usize, n: &str, within: &str| format!("a/Uses.java:{line}: call{n} in Uses.{within}");
    assert_eq!(numbers(&repo, &["refs", "byName"]), [
        u(8, " [3]", "field"), u(9, " [3]", "local"), u(9, " [5]", "local"), u(10, " [3]", "lambda"), u(10, " [3]", "lambda"),
        u(11, " [2]", "two"), u(11, " [5]", "two"), u(12, " [3]", "doubt"), u(12, "", "doubt"), u(13, " [5]", "hidden.f"),
    ]);
    // With its type, what can never be this method is left out, and what can or is not known stays.
    assert_eq!(numbers(&repo, &["refs", "Other.byName"]), [u(9, " [5]", "local"), u(11, " [5]", "two"), u(13, " [5]", "hidden.f"), u(12, "", "doubt")]);
    let answer = repo.same(&["refs", "Realms.byName"]);
    assert!(answer.starts_with("Realms.byName: 3 uses of byName left out") && answer.contains("jpa.byName"), "{answer}");
    assert_eq!(numbers(&repo, &["refs", "Realm.grant"]), [u(14, " [1]", "grants")]);
    assert!(repo.same(&["refs", "Realm.grant"]).starts_with("Realm.grant, which a type above declares: 1 use of grant left out"));
    // `Low` is a `Realms` by a class of Kotlin.
    repo.write("k/Mid.kt", "package k\nabstract class Mid : m.Realms\n");
    repo.write("k/Low.java", "package k;\nclass Low extends Mid { public m.Realm byName(String name) { return null; } }\nclass Asks { void f(Low low) { low.byName(\"a\"); } }\n");
    assert!(repo.same(&["refs", "Realms.byName"]).contains("low.byName"));
    // What the compiler adds to an enum and to a record.
    repo.write("e/Kinds.java", "package e;\ninterface Named { static Object[] values() { return null; } String label(); }\nenum Kind implements Named { A; public String label() { return null; } }\nrecord Tag(String label) implements Named {}\nclass F { void f(Tag t, Kind k) { Kind.values(); t.label(); k.label(); } }\nclass G { static void values() {} }\n");
    assert_eq!(numbers(&repo, &["refs", "values"]), ["e/Kinds.java:5: call in F.f"]);
    assert_eq!(numbers(&repo, &["refs", "label", "-k", "call"]).len(), 2);
}

/// The lines of each group in the answer for `Type.name`.
fn groups(answer: &str) -> [Vec<String>; 3] {
    let mut out = [vec![], vec![], vec![]];
    let mut at = None;
    for line in answer.lines() {
        at = match line {
            l if l.starts_with("surely ") => Some(0),
            l if l.starts_with("of a type above or below it") => Some(1),
            l if l.starts_with("not known, because") => Some(2),
            l if l.starts_with("other lines with the word") => None,
            l => {
                if let Some(at) = at {
                    out[at].push(l.splitn(3, ':').take(2).collect::<Vec<_>>().join(":"));
                }
                continue;
            }
        };
    }
    out
}

#[test]
fn the_sure_uses_of_a_member_come_first() {
    let repo = Repo::new("sure-uses-first");
    repo.write("m/Base.java", "package m;\npublic interface Base { String route(); }\n");
    repo.write("m/Source.java", "package m;\npublic class Source implements Base {\n  private String route;\n  public String route() { return route; }\n}\n");
    repo.write("m/Request.java", "package m;\npublic class Request {\n  public Request route(String r) { return this; }\n  public Request route(Integer r) { return this; }\n  public String route() { return null; }\n}\n");
    repo.write("m/route/Table.java", "package m.route;\npublic class Table {}\n");
    repo.write("a/Uses.java", &[
        "package a;", "import m.*;", "import m.route.Table;", "import lib.Router;", "class Uses extends lib.Case {",
        "  void sure(Source s) { s.route(); }",
        "  void above(Base b) { b.route(); }",
        "  void unknown(lib.Box<Source> all) { all.get(0).route(); }",
        "  void overloads(Request r, Object o) { r.route(null); }",
        "  void library() { Router.route(); }",
        "  void variable(String route) { System.out.println(route); }",
        "  void referred(java.util.stream.Stream<Object> s) { s.map(Request::route); s.map(Source::route); }",
        "  void own() { route(1); }",
        "  void route(int n) {}",
        "}",
    ].join("\n"));
    let u = |line: usize| format!("a/Uses.java:{line}");
    let answer = repo.same(&["refs", "Source.route"]);
    let [sure, related, unknown] = groups(&answer);
    assert_eq!(sure, [u(6), u(12), "m/Source.java:4".into()], "{answer}");
    assert_eq!(related, [u(7)], "{answer}");
    assert_eq!(unknown, [u(8)], "{answer}");
    // Each of the overloads is the one that was asked for.
    let answer = repo.same(&["refs", "Request.route"]);
    let [sure, related, unknown] = groups(&answer);
    assert_eq!((sure, related), (vec![u(9), u(12)], vec![]), "{answer}");
    assert_eq!(unknown, [u(8)], "{answer}");
    // Without a type, the answer is in the order of the files.
    assert!(!repo.same(&["refs", "route"]).contains("surely"));
    // A name that is imported from a type can be the one.
    repo.write("a/Still.java", "package a;\nimport static m.Help.*;\nclass Still { void f() { assist(); } }\n");
    repo.write("m/Help.java", "package m;\npublic class Help { public static void assist() {} }\nclass More { static void assist() {} }\n");
    assert!(repo.same(&["refs", "Help.assist"]).contains("a/Still.java:3"));
    // The element of an annotation stays too.
    repo.write("m/Mark.java", "package m;\npublic @interface Mark { String tag(); }\nclass Tagged { String tag() { return null; } }\n");
    repo.write("a/Marked.java", "package a;\n@m.Mark(tag = \"x\") class Marked { void f(m.Tagged t) { t.tag(); } }\n");
    let answer = repo.same(&["refs", "Mark.tag"]);
    assert!(answer.contains("a/Marked.java:2") && !answer.contains("t.tag()\n"), "{answer}");
}

/// Each line says whose `tag` javac takes: `/*A*/`, or `/*-*/` for one that is in no file of the repository.
#[test]
fn generic_types_tell_which_method_is_called() {
    let repo = Repo::new("generic-receivers");
    repo.write("m/src/main/java/p/A.java", "package p;\npublic class A { public String tag() { return null; } public A next() { return this; } public static A make() { return null; } }\n");
    repo.write("m/src/main/java/p/B.java", "package p;\npublic class B { public String tag() { return null; } public A toA() { return null; } }\n");
    // Another module has types of the same full names for its tests.
    repo.write("n/src/test/java/p/A.java", "package p;\npublic class A { public String tag() { return null; } }\n");
    repo.write("m/src/main/java/p/Box.java", "package p;\npublic class Box<T extends A> { T held; public T get() { return held; } public <V> V as(Class<V> c) { return null; } public <E> void each(Class<E> c, Fun<E> f) {} void own() { held.tag(); } }\n");
    repo.write("m/src/main/java/p/Fun.java", "package p;\npublic interface Fun<X> { void run(X x); }\n");
    repo.write("m/src/main/java/p/Sub.java", "package p;\npublic class Sub extends Box<Sub.Deep> { public static class Deep extends A { public String tag() { return null; } } }\n");
    let lines = [
        "package q;", "import java.util.*;", "import java.util.function.*;", "import java.util.stream.*;", "import p.*;", "import static p.A.make;", "class Uses {",
        "  void list(List<A> a, Set<B> b) { a.get(0).tag(); /*A*/",
        "    b.iterator().next().tag(); /*B*/",
        "    for (var x : b) x.tag(); /*B*/",
        "  }",
        "  void stream(List<A> a, List<B> b) { a.stream().filter(x -> x.tag() != null); /*A*/",
        "    b.stream().map(x -> x.toA()).forEach(x -> x.tag()); /*A*/",
        "    b.stream().map(B::toA).map(A::next).findFirst().get().tag(); /*A*/",
        "    b.stream().collect(Collectors.toMap(x -> x.tag(), x -> x)); /*B*/",
        "    b.stream().sorted(Comparator.comparing(x -> x.tag())); /*B*/",
        "  }",
        "  void map(Map<String, B> m) { for (Map.Entry<String, B> e : m.entrySet()) e.getValue().tag(); /*B*/",
        "    m.forEach((k, v) -> v.tag()); /*B*/",
        "    m.values().stream().anyMatch(v -> v.tag() == null); /*B*/",
        "  }",
        "  void box(Box<?> any, Box raw, Box<Sub.Deep> deep) { any.get().tag(); /*A*/",
        "    raw.get().tag(); /*A*/",
        "    deep.get().tag(); /*D*/",
        "    new Sub().get().tag(); /*D*/",
        "    any.as(B.class).tag(); /*B*/",
        "    any.each(B.class, x -> x.tag()); /*B*/",
        "  }",
        "  void anonymous() { new Fun<B>() { A mine; public void run(B b) { mine.tag(); } }; /*A*/",
        "    make().tag(); /*A*/",
        "    Optional.of(make()).map(x -> x.toString()).get().tag(); /*-*/",
        "  }",
        "  void library(lib.Thing t, Supplier<B> s) { s.get().tag(); /*B*/",
        "    t.getClass().tag(); /*-*/",
        "  }",
        "}",
    ];
    repo.write("m/src/main/java/q/Uses.java", &lines.join("\n"));
    let whose = |mark: &str| -> Vec<String> {
        let of = |(i, l): (usize, &&str)| l.ends_with(&format!("/*{mark}*/")).then(|| format!("m/src/main/java/q/Uses.java:{}", i + 1));
        lines.iter().enumerate().filter_map(of).collect()
    };
    for (name, mark) in [("A.tag", "A"), ("B.tag", "B"), ("Sub.Deep.tag", "D")] {
        let answer = repo.same(&["refs", name, "m/src/main/java/q"]);
        let [sure, _, unknown] = groups(&answer);
        assert_eq!(sure, whose(mark), "{answer}");
        assert_eq!(unknown, Vec::<String>::new(), "{answer}");
    }
}

/// A class has a method from its superclass, also when a nearer interface asks for it.
#[test]
fn the_method_of_a_superclass_is_meant_and_not_that_of_an_interface() {
    let repo = Repo::new("superclass-first");
    repo.write("p/All.java", "package p;\nclass Top { public String right() { return null; } }\nclass Mid extends Top {}\ninterface Sided { String right(); }\nclass Low extends Mid implements Sided {\n  String f() { return right(); }\n}\ninterface Else { String right(); }\n");
    for (name, group) in [("Top.right", 0), ("Sided.right", 1)] {
        let answer = repo.same(&["refs", name]);
        assert_eq!(answer.contains("surely"), group == 0, "{answer}");
        assert!(answer.contains("p/All.java:6: call"), "{answer}");
    }
    assert!(!repo.same(&["refs", "Else.right"]).contains("p/All.java:6: call"));
}

/// A private member is not inherited, so the variable or the method around the class is meant.
#[test]
fn a_private_member_hides_nothing_below_its_type() {
    let repo = Repo::new("private-members");
    repo.write("p/All.java", "package p;\nclass Values { void next() {} }\nclass Other { void next() {} }\nclass Base { private Other values; private void step() {} }\nclass Outer {\n  void step() {}\n  void f(Values values) { new Base() { void g() { values.next(); step(); } }; }\n  class In extends Base { void h() { step(); } }\n}\n");
    let answer = repo.same(&["refs", "Values.next"]);
    assert!(answer.contains("surely Values.next, 1:\np/All.java:7: call"), "{answer}");
    let answer = repo.same(&["refs", "Outer.step"]);
    assert!(answer.contains("surely Outer.step, 2:\np/All.java:7: call") && answer.contains("p/All.java:8: call"), "{answer}");
}

/// Agents point at a declaration to say which one they mean, and count its column wrong.
#[test]
fn a_place_means_the_declaration_there() {
    let repo = Repo::new("refs-of-a-place");
    repo.write("p/A.java", "package p;\nclass A {\n  String tag() { return null; }\n  int x, y;\n}\nclass B { String tag() { return null; } }\nclass C { void f(A a, B b) {\n  a.tag();\n  b.tag();\n} }\n");
    let wanted = repo.same(&["refs", "p.A.tag"]);
    assert!(wanted.contains("p/A.java:8") && !wanted.contains("p/A.java:9"), "{wanted}");
    for args in [&["refs", "p/A.java:3"][..], &["refs", "p/A.java:3:10"], &["refs", "p/A.java:3:1"], &["refs", "tag", "p/A.java:3:9"], &["refs", "p/A.java:3", "tag"]] {
        assert_eq!(repo.same(args), wanted, "{args:?}");
    }
    // With several on the line, a wrong column says nothing.
    assert_eq!(repo.run(&["refs", "p/A.java:4:1"]).status.code(), Some(2));
}

#[test]
fn the_variable_of_a_pattern_is_known_only_where_it_is() {
    let repo = Repo::new("pattern-variables");
    // Each call says whose method javac takes. [1] and [2] are in the files of every test.
    let flow = [
        "package p;", "class Service { void close() {} void own() {} }", "class Other { void close() {} void own() {} }", "class Flow {", "  Service s;",
        "  void both(Object o) { if (o instanceof Other s) { s.close(); /*O*/ } else {", "    s.close(); /*S*/ }", "    s.close(); /*S*/ }",
        "  void early(Object o) { if (!(o instanceof Other s)) {", "      s.close(); /*S*/", "      return; }", "    s.close(); /*O*/ }",
        "  void and(Object o) { boolean x = o instanceof Other s && s.equals(o);", "    s.close(); /*S*/ }",
        "  void or(Object o) { if (!(o instanceof Other s) || s.equals(o)) { throw null; }", "    s.close(); /*O*/ }",
        "  void cases(Object o) { switch (o) { case Other s -> s.close(); /*O*/", "    default -> s.close(); /*S*/ } }",
        "  void loop(Object o) { while (!(o instanceof Other s)) {", "      s.close(); /*S*/ }", "    s.close(); /*O*/ }",
        "  void unclear(Object o) { if (!(o instanceof Other s)) { if (o == null) return; else throw null; }", "    s.close(); /*?*/ }",
        "  void captured(Object o) { if (o instanceof Other s) { new Object() { void f() {", "    s.close(); /*?*/ } }; } }",
        "  void one(Object o) { Object r = o instanceof Other s ? s.toString() :", "    s.toString();", "    s.close(); /*S*/ }",
        "}",
    ];
    repo.write("p/Flow.java", &flow.join("\n"));
    let expected = |mark: &str| -> Vec<usize> { (1..).zip(flow).filter(|(_, l)| l.contains(mark)).map(|(n, _)| n).collect() };
    let found = |n: &str| -> Vec<usize> {
        let of = format!("call{n} in Flow.");
        numbers(&repo, &["refs", "close"]).iter().filter(|l| l.contains(&of)).map(|l| l.split(':').nth(1).unwrap().parse().unwrap()).collect()
    };
    assert_eq!(found(" [3]"), expected("/*S*/"), "{}", repo.same(&["refs", "close"]));
    assert_eq!(found(" [4]"), expected("/*O*/"));
    assert_eq!(found(""), expected("/*?*/"));
}

#[test]
fn methods_with_other_types_of_parameters_are_not_overridden() {
    let repo = Repo::new("overloads-not-overrides");
    repo.write("a/Item.java", "package a;\npublic class Item {}\n");
    repo.write("b/Item.java", "package b;\npublic class Item {}\n");
    repo.write("p/Base.java", "package p;\nclass Base { void send(String s) {} void save(a.Item i) {} void same(String s, a.Item i) {} void all(String[] s) {} }\n");
    repo.write("p/Child.java", "package p;\nimport a.Item;\nclass Child extends Base { void send(String... s) {} void save(b.Item i) {} void same(java.lang.String s, Item i) {} void all(String... s) {} void keep(String s, Item i) {} }\n");
    repo.write("p/Uses.java", "package p;\nclass Uses {\n  void f(Child c, a.Item i) {\n    c.send(\"x\");\n    c.save(i);\n    c.all(null);\n  }\n}\n");
    let at = |line: usize, n: &str| vec![format!("p/Uses.java:{line}: call{n} in Uses.f")];
    assert_eq!(numbers(&repo, &["refs", "send"]), at(4, ""));
    assert_eq!(numbers(&repo, &["refs", "save"]), at(5, ""));
    assert_eq!(numbers(&repo, &["refs", "all"]), at(6, " [2]"));
    // Neither of them is surely meant, and none may be missed.
    for name in ["Base.send", "Child.send", "Base.save", "Child.save"] {
        let answer = repo.same(&["refs", name]);
        assert!(answer.contains("p/Uses.java:") && !answer.contains("surely"), "{answer}");
    }
}

#[test]
fn inherit_says_that_all_levels_are_there() {
    let repo = Repo::new("levels-in-the-first-line");
    repo.write("A.java", "interface Top {}\ninterface Middle extends Top {}\nclass Low implements Middle {}\nclass Other implements Top {}\n");
    assert!(repo.same(&["refs", "Top", "-k", "inherit"]).contains("; all levels are here, 1 of them through another type"));
    assert!(repo.same(&["refs", "Middle", "-k", "inherit"]).contains("; nothing inherits from these types in turn"));
    assert!(repo.same(&["refs", "Middle", "-k", "inherit", "--no-tests"]).contains("; the types below them were searched too"));
    // The supertype has a name with a package or an outer type.
    repo.write("b/Outer.java", "package b;\npublic class Outer { public interface Part<T> {} public static class Whole {} }\n");
    repo.write("a/Uses.java", "package a;\nclass One implements b.Outer.Part<String> {}\nclass Two extends b.Outer.Whole {}\nclass Three extends Two {}\n");
    let answer = repo.same(&["refs", "Part", "-k", "inherit"]);
    assert!(answer.contains("a/Uses.java:2: inherit in One"), "{answer}");
    let answer = repo.same(&["refs", "Whole", "-k", "inherit"]);
    assert!(answer.contains("a/Uses.java:3: inherit in Two") && answer.contains("in Three"), "{answer}");
    let answer = repo.same(&["refs", "Outer"]);
    assert!(!answer.contains("inherit"), "{answer}");
}
