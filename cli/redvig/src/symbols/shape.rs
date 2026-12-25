//! Finds code by its shape: `kmalloc($SIZE, GFP_ATOMIC)` (specs/cli/code.md).
//!
//! The pattern is not parsed, since a part such as `catch ($E) { }` is no program in any language. It is compared
//! with the tokens of the file, and the tree of the file says what a placeholder can stand for, and what is whole.

use std::collections::HashSet;
use std::ops::Range;

use tree_sitter::Tree;

/// A part of a pattern.
#[derive(Debug, PartialEq)]
enum Item {
    /// Without white space.
    Text(Vec<u8>),
    Space,
    /// One node, `$NAME`; the number is that of the name, and `$_` has none.
    One(Option<usize>),
    /// Any number of nodes beside each other, `$$$NAME`.
    Many(Option<usize>),
}

pub struct Shape {
    items: Vec<Item>,
    names: usize,
    /// A name stands twice, so what fits depends on what it stood for before.
    repeated: bool,
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80
}

impl Shape {
    pub fn new(pattern: &str) -> Result<Shape, String> {
        let text = pattern.trim().as_bytes();
        let (mut items, mut names, mut repeated): (Vec<Item>, Vec<&[u8]>, bool) = (vec![], vec![], false);
        let mut at = 0;
        while at < text.len() {
            let rest = &text[at..];
            if rest[0].is_ascii_whitespace() {
                items.push(Item::Space);
                at += rest.iter().take_while(|b| b.is_ascii_whitespace()).count();
                continue;
            }
            let many = rest.starts_with(b"$$$");
            let sign = if many { 3 } else { 1 };
            let name = &rest[sign.min(rest.len())..];
            let name = &name[..name.iter().take_while(|b| is_word(**b)).count()];
            // `$name` and `$1` are text of the language.
            let named = name.first().is_some_and(|b| b.is_ascii_uppercase() || *b == b'_') && !name.iter().any(|b| b.is_ascii_lowercase() || *b >= 0x80);
            if rest[0] == b'$' && (named || (many && name.is_empty())) {
                if at > 0 && is_word(text[at - 1]) {
                    return Err(format!("${} follows a letter: a placeholder stands for a whole name or more; \\$ is a plain dollar sign", String::from_utf8_lossy(name)));
                }
                let number = (!name.is_empty() && name != b"_").then(|| {
                    names.iter().position(|n| *n == name).inspect(|_| repeated = true).unwrap_or_else(|| {
                        names.push(name);
                        names.len() - 1
                    })
                });
                items.push(if many { Item::Many(number) } else { Item::One(number) });
                at += sign + name.len();
                continue;
            }
            if rest.starts_with(b"\\$") {
                at += 1;
            }
            match items.last_mut() {
                Some(Item::Text(t)) => t.push(text[at]),
                _ => items.push(Item::Text(vec![text[at]])),
            }
            at += 1;
        }
        if !items.iter().any(|i| matches!(i, Item::Text(_))) {
            return Err("a pattern needs some text besides the placeholders".into());
        }
        if matches!(items[0], Item::Many(_)) || matches!(items.last(), Some(Item::Many(_))) {
            return Err("$$$ needs text on both sides, as in f($$$)".into());
        }
        Ok(Shape { items, names: names.len(), repeated })
    }

    /// The first bracket without its partner, which can only be right in a string.
    pub fn open_bracket(&self) -> Option<char> {
        let texts = self.items.iter().filter_map(|i| if let Item::Text(t) = i { Some(t) } else { None });
        let count = |b: u8| texts.clone().flatten().filter(|x| **x == b).count();
        [(b'(', b')'), (b'[', b']'), (b'{', b'}')].into_iter().find(|(a, b)| count(*a) != count(*b)).map(|(a, _)| char::from(a))
    }

    /// Words that stand in each file with a match.
    pub fn words(&self) -> Vec<String> {
        let texts = self.items.iter().filter_map(|i| if let Item::Text(t) = i { Some(t) } else { None });
        let words = texts.flat_map(|t| t.split(|b| !is_word(*b))).filter(|w| !w.is_empty());
        let mut words: Vec<String> = words.map(|w| String::from_utf8_lossy(w).into_owned()).collect();
        words.sort();
        words.dedup();
        words
    }

    /// The matches, in the order of the text, one for each place where one begins.
    pub fn find(&self, code: &Code, stop: &dyn Fn() -> bool) -> Vec<Range<usize>> {
        let mut out = vec![];
        for first in 0..code.tokens.len() {
            if first % 1024 == 0 && stop() {
                break;
            }
            if let Item::Text(t) = &self.items[0]
                && code.token(first)[0] != t[0]
            {
                continue;
            }
            let mut attempt = Attempt { shape: self, code, first, bound: vec![None; self.names], failed: HashSet::new(), steps: 0, stop };
            if let Some(end) = attempt.from(0, first, 0) {
                out.push(code.tokens[first].start..code.tokens[end - 1].end);
            }
        }
        out
    }
}

/// A node of the tree, by its tokens.
struct Node {
    tokens: Range<usize>,
    parent: usize,
    /// The node after it and all in it.
    after: usize,
    /// Not only a sign or a keyword.
    named: bool,
}

/// The tokens of a file, without comments, and the tree above them.
pub struct Code<'a> {
    text: &'a [u8],
    tokens: Vec<Range<usize>>,
    /// In the order of the text, a parent before its children.
    nodes: Vec<Node>,
    /// The outermost node that begins with a token.
    first: Vec<usize>,
}

impl<'a> Code<'a> {
    pub fn new(tree: &Tree, text: &'a [u8]) -> Code<'a> {
        let mut code = Code { text, tokens: vec![], nodes: vec![], first: vec![] };
        let mut cursor = tree.walk();
        let mut open: Vec<usize> = vec![];
        // Up to where the text is in tokens.
        let mut covered = 0;
        loop {
            let node = cursor.node();
            let range = node.byte_range();
            let mut deeper = false;
            if node.kind().contains("comment") {
                code.gap(covered..range.start, &open);
                covered = covered.max(range.end);
            } else {
                code.gap(covered..range.start, &open);
                covered = covered.max(range.start);
                let number = code.open(node.is_named(), &open);
                if cursor.goto_first_child() {
                    open.push(number);
                    deeper = true;
                } else {
                    code.push(range.clone());
                    covered = covered.max(range.end);
                    code.close(number);
                }
            }
            if deeper {
                continue;
            }
            while !cursor.goto_next_sibling() {
                if !cursor.goto_parent() {
                    return code;
                }
                let end = cursor.node().end_byte();
                code.gap(covered..end, &open);
                covered = covered.max(end);
                if let Some(number) = open.pop() {
                    code.close(number);
                }
            }
        }
    }

    fn open(&mut self, named: bool, open: &[usize]) -> usize {
        let at = self.tokens.len();
        self.nodes.push(Node { tokens: at..at, parent: open.last().copied().unwrap_or(usize::MAX), after: 0, named });
        self.nodes.len() - 1
    }

    fn close(&mut self, number: usize) {
        let (tokens, after) = (self.tokens.len(), self.nodes.len());
        let node = &mut self.nodes[number];
        (node.tokens.end, node.after) = (tokens, after);
    }

    fn push(&mut self, range: Range<usize>) {
        if range.end > self.text.len() || self.text[range.clone()].trim_ascii().is_empty() {
            return;
        }
        let at = self.tokens.len();
        let mut first = self.nodes.len() - 1;
        // Nodes without a token of their own can stand between.
        while first > 0 && self.nodes[first - 1].tokens.start == at {
            first -= 1;
        }
        self.first.push(first);
        self.tokens.push(range);
    }

    /// Text that the parser has in no node, or that it was not shown, is a token too.
    fn gap(&mut self, range: Range<usize>, open: &[usize]) {
        if range.start >= range.end || range.end > self.text.len() {
            return;
        }
        let text = &self.text[range.clone()];
        let skipped = text.len() - text.trim_ascii_start().len();
        let len = text.trim_ascii().len();
        if len > 0 {
            let number = self.open(false, open);
            self.push(range.start + skipped..range.start + skipped + len);
            self.close(number);
        }
    }

    fn token(&self, i: usize) -> &'a [u8] {
        &self.text[self.tokens[i].clone()]
    }

    /// The nodes that begin with a token, the largest first.
    fn nodes_at(&self, token: usize) -> impl Iterator<Item = usize> {
        let first = self.first.get(token).copied().unwrap_or(self.nodes.len());
        (first..self.nodes.len()).take_while(move |n| self.nodes[*n].tokens.start == token).filter(move |n| self.nodes[*n].tokens.end > token)
    }

    /// Where a node ends, and each of its siblings behind it.
    fn ends(&self, node: usize) -> impl Iterator<Item = usize> {
        let parent = self.nodes[node].parent;
        let next = move |n: &usize| Some(self.nodes[*n].after).filter(|a| self.nodes.get(*a).is_some_and(|x| x.parent == parent));
        std::iter::successors(Some(node), next).map(|n| self.nodes[n].tokens.end)
    }

    /// Whether these tokens are nodes beside each other, and nothing is cut.
    fn is_whole(&self, tokens: Range<usize>) -> bool {
        self.nodes_at(tokens.start).any(|n| self.ends(n).take_while(|e| *e <= tokens.end).any(|e| e == tokens.end))
    }

    /// Whether a name behind a dot begins here, and its node ends there: `f(x)` in `a.f(x)`.
    fn is_member(&self, tokens: Range<usize>) -> bool {
        if tokens.start == 0 || !matches!(self.token(tokens.start - 1), b"." | b"->" | b"::" | b"?." | b"!!." | b".?") {
            return false;
        }
        let mut node = self.first[tokens.start];
        while node != usize::MAX {
            if self.nodes[node].tokens.end >= tokens.end {
                return self.nodes[node].tokens.end == tokens.end;
            }
            node = self.nodes[node].parent;
        }
        false
    }
}

struct Attempt<'a> {
    shape: &'a Shape,
    code: &'a Code<'a>,
    first: usize,
    /// The tokens that each name stands for.
    bound: Vec<Option<Range<usize>>>,
    /// Items and tokens from which nothing fits.
    failed: HashSet<(usize, usize)>,
    steps: usize,
    stop: &'a dyn Fn() -> bool,
}

impl Attempt<'_> {
    /// Compares from an item on, beginning in a token. Returns the token behind the match.
    fn from(&mut self, item: usize, mut token: usize, mut offset: usize) -> Option<usize> {
        for (number, i) in self.shape.items.iter().enumerate().skip(item) {
            match i {
                Item::Text(text) => {
                    for (k, b) in text.iter().enumerate() {
                        let mut now = self.code.tokens.get(token).map(|_| self.code.token(token))?;
                        // `f(a, b,)`
                        if offset == 0 && now == b"," && matches!(b, b')' | b']' | b'}') {
                            token += 1;
                            now = self.code.tokens.get(token).map(|_| self.code.token(token))?;
                        }
                        // Two words are apart in the file, so they are in the pattern.
                        if now[offset] != *b || (offset == 0 && k > 0 && is_word(*b) && is_word(text[k - 1])) {
                            return None;
                        }
                        offset += 1;
                        if offset == now.len() {
                            (token, offset) = (token + 1, 0);
                        }
                    }
                }
                Item::Space => {
                    let now = if token < self.code.tokens.len() { self.code.token(token) } else { &[] };
                    let blank = now[offset..].iter().take_while(|b| b.is_ascii_whitespace()).count();
                    if offset > 0 && blank == 0 {
                        return None;
                    }
                    offset += blank;
                    if offset > 0 && offset == now.len() {
                        (token, offset) = (token + 1, 0);
                    }
                }
                Item::One(name) => {
                    if offset > 0 {
                        return None;
                    }
                    let code = self.code;
                    let ends = code.nodes_at(token).filter(|n| code.nodes[*n].named).map(|n| code.nodes[n].tokens.end);
                    return self.any(number, token, *name, ends);
                }
                Item::Many(name) => {
                    if offset > 0 {
                        return None;
                    }
                    let code = self.code;
                    // The smallest node first: with its siblings, it reaches the least.
                    let nodes: Vec<usize> = code.nodes_at(token).collect();
                    let ends = std::iter::once(token).chain(nodes.into_iter().rev().flat_map(move |n| code.ends(n)));
                    return self.any(number, token, *name, ends);
                }
            }
        }
        if offset > 0 {
            return None;
        }
        let named = matches!(self.shape.items[0], Item::Text(_));
        let whole = |end: usize| self.code.is_whole(self.first..end) || (named && self.code.is_member(self.first..end));
        if whole(token) {
            return Some(token);
        }
        let ends = match self.code.tokens.get(token).map(|_| self.code.token(token)) {
            // The `;` of a statement can be left out.
            Some(b";") => whole(token + 1),
            // So can the lambda behind a call: `f(x) { }`.
            Some(b"{") if token > 0 && self.code.token(token - 1) == b")" => self.code.nodes_at(token).any(|n| whole(self.code.nodes[n].tokens.end)),
            _ => false,
        };
        ends.then_some(token)
    }

    /// Tries each end of a placeholder.
    fn any(&mut self, item: usize, token: usize, name: Option<usize>, ends: impl Iterator<Item = usize>) -> Option<usize> {
        let mut last = None;
        for end in ends {
            // Nodes in each other often end together.
            if last == Some(end) || (!self.shape.repeated && self.failed.contains(&(item, end))) {
                continue;
            }
            last = Some(end);
            self.steps += 1;
            if self.steps.is_multiple_of(4096) && (self.stop)() {
                return None;
            }
            let before = name.and_then(|n| self.bound[n].clone());
            if let Some(b) = &before
                && !(b.len() == end - token && b.clone().zip(token..end).all(|(a, b)| self.code.token(a) == self.code.token(b)))
            {
                continue;
            }
            if let Some(n) = name.filter(|_| before.is_none()) {
                self.bound[n] = Some(token..end);
            }
            if let Some(found) = self.from(item + 1, end, 0) {
                return Some(found);
            }
            if let Some(n) = name.filter(|_| before.is_none()) {
                self.bound[n] = None;
            }
            self.failed.insert((item, end));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::symbols::extract::Extractor;
    use crate::symbols::languages::LANGUAGES;

    fn find(language: &str, pattern: &str, text: &str) -> Vec<String> {
        let number = LANGUAGES.iter().position(|l| l.name == language).unwrap();
        let tree = Extractor::default().tree(number, text.as_bytes()).unwrap();
        let shape = Shape::new(pattern).unwrap();
        let found = shape.find(&Code::new(&tree, text.as_bytes()), &|| false);
        for r in &found {
            assert!(shape.words().iter().all(|w| text[r.clone()].contains(&w[..])), "{pattern}: a word is missing in {:?}", &text[r.clone()]);
        }
        found.into_iter().map(|r| text[r].split_whitespace().collect::<Vec<_>>().join(" ")).collect()
    }

    #[test]
    fn matches_of_each_language() {
        let mut wrong = String::new();
        let java = "class A { void f() throws E { int x = 1; a.b.close(); close();\n try { g(x, x); } catch (E e) { }\n try { } catch (E | F e) { log(e); }\n if (x == null) return; h(\"a b\", ' '); new B<C>(1) { int y; }; x = x + 1; y = x + 1; g(1, 2, 3); } }";
        let c = "int f(int n)\n{\n\tp = kmalloc(sizeof(*p) + n, /* why */\n\t\tGFP_ATOMIC);\n\tq->ops->go(kmalloc(n, GFP_KERNEL));\n\tif (!p) return -ENOMEM;\n\tfor (i = 0; i < n; i++) { }\n\treturn unsigned_x + (unsigned int)n;\n}\n";
        let go = "package a\nfunc f() (int, error) {\n\tx, err := g(1)\n\tif err != nil {\n\t\treturn 0, err\n\t}\n\tdefer x.Body.Close()\n\tfor i := range x {\n\t}\n\treturn h(x...), nil\n}\n";
        let python = "def f(a, *b):\n    if a is None:\n        return g(a, key='it s')  # why\n    try:\n        a.b.c(1)\n    except (E, F):\n        pass\n    return [x for x in a if x]\n";
        let js = "const { a } = require('x'); f(() => { g(); h(); }); a.b.f(1); x === null; `a ${b} c`; $('x'); $X(1);";
        let kotlin = "fun f(a: Int) = g { it.close() }\nval x = a!!.b(1)\nclass A { override fun h() { b(1); val s = \"$x and\" } }\n";
        let rust = "fn f() -> R { let x = a.b()?.unwrap(); match x { Some(y) => y, None => return Err(e) } ; v.push(x.clone()); println!(\"{x}\") }";
        let cpp = "template <typename T> std::vector<std::vector<T>> a() { return std::make_unique<T>(1); }\nvoid B::c() { this->d(1); std::move(x); }";
        let ts = "type A = Array<B>; function f(x: string): void { (x as any).y(); g<B>(x); }";
        for (language, text, pattern, expected) in [
            ("java", java, "$X.close()", &["a.b.close()"][..]),
            ("java", java, "close()", &["close()", "close()"]),
            ("java", java, "catch ($E) { }", &["catch (E e) { }"]),
            ("java", java, "catch ($$$) { $$$ }", &["catch (E e) { }", "catch (E | F e) { log(e); }"]),
            ("java", java, "g($A, $A)", &["g(x, x)"]),
            ("java", java, "g($A, $B)", &["g(x, x)"]),
            ("java", java, "g($_, $$$)", &["g(x, x)", "g(1, 2, 3)"]),
            ("java", java, "g($$$, 3)", &["g(1, 2, 3)"]),
            ("java", java, "if ($X == null) return", &["if (x == null) return"]),
            ("java", java, "h(\"a b\", $X)", &["h(\"a b\", ' ')"]),
            ("java", java, "h(\"ab\", $X)", &[]),
            ("java", java, "h(\"a  b\",$X)", &["h(\"a b\", ' ')"]),
            ("java", java, "new B<$T>($$$)", &["new B<C>(1)"]),
            ("java", java, "$X = $X + 1", &["x = x + 1"]),
            ("java", java, "intx = 1", &[]),
            ("java", java, "int x=1", &["int x = 1"]),
            ("java", java, "void f()", &["void f()"]),
            ("c", c, "kmalloc($SIZE, GFP_ATOMIC)", &["kmalloc(sizeof(*p) + n, /* why */ GFP_ATOMIC)"]),
            ("c", c, "kmalloc($$$)", &["kmalloc(sizeof(*p) + n, /* why */ GFP_ATOMIC)", "kmalloc(n, GFP_KERNEL)"]),
            ("c", c, "go($X)", &["go(kmalloc(n, GFP_KERNEL))"]),
            ("c", c, "$P = kmalloc($$$);", &["p = kmalloc(sizeof(*p) + n, /* why */ GFP_ATOMIC);"]),
            ("c", c, "if (!$P) return -$E;", &["if (!p) return -ENOMEM;"]),
            ("c", c, "for ($$$; $I < $N; $I++) {}", &["for (i = 0; i < n; i++) { }"]),
            ("c", c, "(unsigned int)$X", &["(unsigned int)n"]),
            ("c", c, "unsigned $X", &["unsigned int"]),
            ("go", go, "$X, err := $F($$$)", &["x, err := g(1)"]),
            ("go", go, "if err != nil { return $$$ }", &["if err != nil { return 0, err }"]),
            ("go", go, "defer $X.Close()", &["defer x.Body.Close()"]),
            ("go", go, "for $I := range $X { }", &["for i := range x { }"]),
            ("python", python, "if $X is None: return $Y", &["if a is None: return g(a, key='it s')"]),
            ("python", python, "g($$$, key='it s')", &["g(a, key='it s')"]),
            ("python", python, "except $E:", &["except (E, F):"]),
            ("python", python, "$X.c($$$)", &["a.b.c(1)"]),
            ("python", python, "[$X for $X in $Y if $X]", &["[x for x in a if x]"]),
            ("javascript", js, "f($$$)", &["f(() => { g(); h(); })", "f(1)"]),
            ("javascript", js, "() => { $$$ }", &["() => { g(); h(); }"]),
            ("javascript", js, "$X === null", &["x === null"]),
            ("javascript", js, "`a ${$X} c`", &["`a ${b} c`"]),
            ("javascript", js, "$('x')", &["$('x')"]),
            ("javascript", js, "\\$X(1)", &["$X(1)"]),
            ("kotlin", kotlin, "$X.close()", &["it.close()"]),
            ("kotlin", kotlin, "b($X)", &["b(1)", "b(1)"]),
            ("kotlin", kotlin, "$X!!.$F($$$)", &["a!!.b(1)"]),
            ("kotlin", kotlin, "override fun $F() { $$$ }", &["override fun h() { b(1); val s = \"$x and\" }"]),
            ("kotlin", kotlin, "\"$x and\"", &["\"$x and\""]),
            ("kotlin", "val a = b!!.f(1) { it }\nval c = d.g(2) { 3 }", "$X!!.f($Y)", &["b!!.f(1)"]),
            ("kotlin", "val a = b!!.f(1) { it }\nval c = d.g(2) { 3 }", "g($Y)", &["g(2)"]),
            ("python", "x = f(a, b,)\ny = f(a, [b,],)", "f($X, $Y)", &["f(a, b,)", "f(a, [b,],)"]),
            ("javascript", "f(a, b,); f([,]);", "f($$$, b)", &["f(a, b,)"]),
            ("rust", rust, "$X?.unwrap()", &["a.b()?.unwrap()"]),
            ("rust", rust, "None => return Err($E)", &["None => return Err(e)"]),
            ("rust", rust, "$V.push($X.clone())", &["v.push(x.clone())"]),
            ("rust", rust, "println!($$$)", &["println!(\"{x}\")"]),
            ("cpp", cpp, "std::vector<$T>", &["std::vector<std::vector<T>>", "std::vector<T>"]),
            ("cpp", cpp, "std::make_unique<$T>($$$)", &["std::make_unique<T>(1)"]),
            ("cpp", cpp, "move($X)", &["move(x)"]),
            ("typescript", ts, "($X as any).$F()", &["(x as any).y()"]),
            ("typescript", ts, "Array<$T>", &["Array<B>"]),
        ] {
            let found = find(language, pattern, text);
            if found != expected {
                wrong += &format!("\n{language} {pattern}\n  found    {found:?}\n  expected {expected:?}");
            }
        }
        assert!(wrong.is_empty(), "{wrong}");
    }

    #[test]
    fn patterns_that_cannot_work() {
        for (pattern, reason) in [("$X", "needs some text"), ("", "needs some text"), ("get$NAME()", "follows a letter"), ("$$$ f()", "both sides"), ("f($$$", "both sides")] {
            let e = Shape::new(pattern).err().unwrap_or_default();
            assert!(e.contains(reason), "{pattern}: {e}");
        }
        assert_eq!((Shape::new("if ($X) {").unwrap().open_bracket(), Shape::new("f($X)").unwrap().open_bracket()), (Some('{'), None));
        assert_eq!(Shape::new("a.$b($C, \\$D, $1)").unwrap().names, 1);
        assert_eq!(Shape::new("foo_bar($X, \"it s\")").unwrap().words(), ["foo_bar", "it", "s"]);
    }

    /// Many placeholders on a long list end in time.
    #[test]
    fn long_lists() {
        let text = format!("f({});", vec!["a"; 20_000].join(", "));
        assert_eq!(find("javascript", "f($$$, b, $$$, $X, $$$)", &text.replace("20_000", "")).len(), 0);
        assert_eq!(find("javascript", "f($$$)", &text).len(), 1);
        let deep = format!("x = {};", vec!["a"; 3_000].join(" + "));
        assert_eq!(find("javascript", "$X = $A + a", &deep).len(), 1);
    }
}
