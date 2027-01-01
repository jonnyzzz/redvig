//! Which declaration a member of Java means, by the type of what stands before it: `session.realms().getRealmByName()`.
//!
//! The types come from the declarations of variables, fields, and methods. Nothing is inferred for generic types and for
//! the parameters of lambdas. Whatever leaves a doubt has no answer: specs/cli/symbols.md, § Which declaration.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

use tree_sitter::{Node, Tree};

use super::declarations;
use crate::symbols::Symbols;
use crate::symbols::extract::{Decl, Extractor, Parsed};
use crate::symbols::languages::{self, LANGUAGES};
use crate::symbols::table::{BODY, Kind, NONE, RefKind};

/// A declaration: its part, its file, and where its name begins.
pub type Id = (usize, usize, usize);

/// How many steps lead from one declaration to the next.
const DEPTH: usize = 24;

struct Source {
    text: Arc<Vec<u8>>,
    parsed: Arc<Parsed>,
    tree: Tree,
    at: (usize, usize),
}

/// A type, and of how many dimensions the array of it is.
#[derive(Clone, Copy, PartialEq)]
struct Type(Id, usize);

/// Interfaces of Java with one method or none.
const SMALL: [(&str, &str); 9] = [
    ("AutoCloseable", "close"),
    ("Callable", "call"),
    ("Closeable", "close"),
    ("Cloneable", ""),
    ("Comparable", "compareTo"),
    ("Runnable", "run"),
    ("Serializable", ""),
    ("Flushable", "flush"),
    ("Iterable", "forEach"),
];

/// The direct supertypes of a type.
#[derive(Default)]
struct Above {
    types: Vec<Id>,
    /// The one of `super`.
    class: Option<Id>,
    /// One is not in the repository.
    external: bool,
    /// The only methods of those that are known all the same.
    small: Vec<&'static str>,
    /// One can be several types of the repository.
    doubt: bool,
}

/// What a name in a file of Java can mean, where a member is asked for.
pub enum Means {
    /// One of these, or what overrides it.
    Members(Vec<Id>),
    /// A member of one of these types, or of one above it.
    Of(Vec<Id>),
    /// A field: never a method of the repository.
    NoMethod,
    /// A local variable, a type, a part of a package, or a member of a type that is not here.
    NoMember,
    Unknown,
}

/// What encloses a place, from the inside out.
enum Scope {
    Named(Id),
    /// An anonymous class, or a constant with a body.
    Unnamed,
}

/// A method: the type that has it, itself, and the types of its parameters.
type Method = (Id, Id, Vec<Vec<u8>>);

type Lazy<K, V> = Mutex<HashMap<K, Arc<OnceLock<V>>>>;

pub struct Types<'a> {
    symbols: &'a Symbols,
    sources: Lazy<(usize, usize), Option<Arc<Source>>>,
    above: Lazy<Id, Arc<Above>>,
    named: Lazy<Vec<u8>, Arc<Vec<(Id, Kind, Vec<String>, String)>>>,
}

thread_local! {
    static EXTRACTOR: RefCell<Extractor> = RefCell::default();
}

fn lazily<K: std::hash::Hash + Eq, V: Clone>(all: &Lazy<K, V>, key: K, make: impl FnOnce() -> V) -> V {
    let cell = all.lock().unwrap().entry(key).or_default().clone();
    cell.get_or_init(make).clone()
}

fn child<'t>(node: Node<'t>, name: &str) -> Option<Node<'t>> {
    node.child_by_field_name(name)
}

fn children(node: Node) -> Vec<Node> {
    node.named_children(&mut node.walk()).collect()
}

fn parameters(method: Node) -> Vec<Node> {
    let all = child(method, "parameters").map(children).unwrap_or_default();
    all.into_iter().filter(|p| matches!(p.kind(), "formal_parameter" | "spread_parameter")).collect()
}

fn parameter_type(parameter: Node) -> Option<Node> {
    child(parameter, "type").or_else(|| children(parameter).into_iter().find(|c| c.kind() != "modifiers"))
}

/// Where the variable of a pattern is, as in `o instanceof Shop s && s.open()`: § 6.3 of the specification of Java.
/// `Err` where that depends on whether a statement ends normally in a way that is not plain.
fn reach(name: Node) -> Result<Vec<std::ops::Range<usize>>, ()> {
    let Some(mut n) = ancestors(name).find(|n| matches!(n.kind(), "instanceof_expression" | "switch_label")) else { return Err(()) };
    if n.kind() == "switch_label" {
        return Ok(n.parent().map(|p| p.byte_range()).into_iter().collect());
    }
    // Whether the variable is there when the expression is true, or when it is false.
    let (mut when, mut out) = (true, Vec::new());
    while let Some(p) = n.parent() {
        let is = |field: &str| child(p, field) == Some(n);
        let mut add = |field: &str| out.extend(child(p, field).map(|c| c.byte_range()));
        match p.kind() {
            "parenthesized_expression" => {}
            "unary_expression" if p.child(0).is_some_and(|o| o.kind() == "!") => when = !when,
            "binary_expression" if p.child(1).is_some_and(|o| o.kind() == if when { "&&" } else { "||" }) => {
                if is("left") {
                    add("right");
                }
            }
            "ternary_expression" if is("condition") => {
                add(if when { "consequence" } else { "alternative" });
                break;
            }
            "if_statement" if is("condition") => {
                add(if when { "consequence" } else { "alternative" });
                // `if (!(o instanceof Shop s)) return;` has it in what follows.
                if !when && child(p, "alternative").is_none() && ends(child(p, "consequence").ok_or(())?).ok_or(())? {
                    out.extend(after(p));
                }
                break;
            }
            "while_statement" | "for_statement" | "do_statement" if is("condition") => {
                if when && p.kind() != "do_statement" {
                    add("body");
                    add("update");
                }
                if !when {
                    // A `break` leaves the loop without it.
                    let mut all = vec![child(p, "body").ok_or(())?];
                    while let Some(n) = all.pop() {
                        if n.kind() == "break_statement" {
                            return Err(());
                        }
                        all.extend(children(n));
                    }
                    out.extend(after(p));
                }
                break;
            }
            _ => break,
        }
        n = p;
    }
    Ok(out)
}

/// What follows a statement in its block.
fn after(statement: Node) -> Option<std::ops::Range<usize>> {
    let block = statement.parent().filter(|b| matches!(b.kind(), "block" | "constructor_body" | "switch_block_statement_group"))?;
    Some(statement.end_byte()..block.end_byte())
}

/// Whether a statement never ends normally. `None` where that takes more than a look at its last part.
fn ends(statement: Node) -> Option<bool> {
    match statement.kind() {
        "return_statement" | "throw_statement" | "break_statement" | "continue_statement" | "yield_statement" => Some(true),
        "block" => children(statement).into_iter().rfind(|n| !n.kind().ends_with("comment")).map_or(Some(false), ends),
        "expression_statement" | "local_variable_declaration" | "assert_statement" | ";" => Some(false),
        _ => None,
    }
}

/// Whether this can only be the name of a type: `StorageException`, and no variable of this name is in the file.
fn like_type(s: &Source, node: Node) -> bool {
    let name = s.text(node);
    name.first().is_some_and(u8::is_ascii_uppercase) && name.iter().any(u8::is_ascii_lowercase) && !s.parsed.locals.iter().any(|l| &s.text[l.name.clone()] == name)
}

fn ancestors(node: Node) -> impl Iterator<Item = Node> {
    std::iter::successors(node.parent(), |n| n.parent())
}

impl Source {
    fn text(&self, node: Node) -> &[u8] {
        &self.text[node.byte_range()]
    }

    fn node(&self, start: usize) -> Option<Node<'_>> {
        self.tree.root_node().descendant_for_byte_range(start, start + 1)
    }

    fn decl(&self, start: usize) -> Option<(u32, &Decl)> {
        self.parsed.decls.iter().enumerate().find(|(_, d)| d.name.start == start).map(|(i, d)| (i as u32, d))
    }

    fn id(&self, d: &Decl) -> Id {
        (self.at.0, self.at.1, d.name.start)
    }

    fn members<'s>(&'s self, of: usize, name: &'s [u8]) -> impl Iterator<Item = &'s Decl> {
        let parent = self.decl(of).map_or(NONE, |d| d.0);
        self.parsed.decls.iter().filter(move |d| parent != NONE && d.parent == parent && &self.text[d.name.clone()] == name)
    }

    /// The local variable that the name at a node means. `Err` in doubt.
    fn local(&self, node: Node) -> Result<Option<&crate::symbols::extract::Local>, ()> {
        let (name, at) = (self.text(node), node.start_byte());
        let all = || self.parsed.locals.iter().filter(|l| &self.text[l.name.clone()] == name);
        let pattern = |l: &crate::symbols::extract::Local| {
            let name = self.node(l.name.start)?;
            matches!(name.parent()?.kind(), "instanceof_expression" | "type_pattern" | "record_pattern_component").then_some(name)
        };
        let (mut found, mut doubt) = (None, false);
        for l in all() {
            let Some(name) = pattern(l) else { continue };
            match reach(name) {
                Ok(reach) if reach.iter().any(|r| r.contains(&at)) => found = Some(l),
                Ok(_) => {}
                Err(()) => {
                    let method = ancestors(name).find(|n| n.kind().ends_with("_body") || n.kind() == "block" && n.parent().is_some_and(|p| p.kind().ends_with("_declaration")));
                    doubt |= at > l.name.start && method.is_none_or(|m| m.byte_range().contains(&at));
                }
            }
        }
        let other = all().filter(|l| l.scope.contains(&at) && pattern(l).is_none()).max_by_key(|l| l.scope.start);
        match found {
            // Around a class in the method can be a variable of this name.
            Some(l) if other.is_none_or(|o| o.scope.start <= l.name.start) => Ok(Some(l)),
            None if doubt => Err(()),
            _ => Ok(other),
        }
    }

    /// The classes around a node, without those whose header it is in.
    fn scopes(&self, node: Node) -> Vec<Scope> {
        let mut out = Vec::new();
        let mut n = node;
        while let Some(parent) = n.parent() {
            if matches!(n.kind(), "class_body" | "interface_body" | "enum_body" | "annotation_type_body") {
                let name = child(parent, "name").filter(|_| parent.kind() != "enum_constant");
                let named = name.and_then(|n| self.decl(n.start_byte()));
                out.push(named.map_or(Scope::Unnamed, |(_, d)| Scope::Named(self.id(d))));
            }
            n = parent;
        }
        out
    }
}

impl<'a> Types<'a> {
    pub fn new(symbols: &'a Symbols) -> Types<'a> {
        Types { symbols, sources: Lazy::default(), above: Lazy::default(), named: Lazy::default() }
    }

    fn source(&self, part: usize, file: usize) -> Option<Arc<Source>> {
        lazily(&self.sources, (part, file), || {
            let p = &self.symbols.parts[part];
            let (path, text) = (p.path(file), p.text(file));
            let language = languages::of(&path, text).filter(|l| LANGUAGES[*l].name == "java")?;
            EXTRACTOR.with_borrow_mut(|e| {
                let (parsed, tree) = (e.parse(language, text)?, e.tree(language, text)?);
                Some(Arc::new(Source { text: Arc::new(text.to_vec()), parsed: Arc::new(parsed), tree, at: (part, file) }))
            })
        })
    }

    fn named(&self, name: &[u8]) -> Arc<Vec<(Id, Kind, Vec<String>, String)>> {
        lazily(&self.named, name.to_vec(), || {
            // What Kotlin declares is known by name only, so it leaves a doubt.
            let java = |f: &super::Found| self.symbols.parts[f.part].table.file(f.file).language.is_some_and(|l| matches!(LANGUAGES[l].name, "java" | "kotlin"));
            let all = declarations(self.symbols, &String::from_utf8_lossy(name)).into_iter().filter(java);
            Arc::new(all.map(|f| ((f.part, f.file, f.decl.name_start), f.decl.kind, f.chain, f.package)).collect())
        })
    }

    /// A file of Java, which is read only once.
    pub fn parsed(&self, part: usize, file: usize) -> Option<Arc<Parsed>> {
        self.source(part, file).map(|s| s.parsed.clone())
    }

    /// The declaration that the member at this place means.
    pub fn member(&self, part: usize, file: usize, start: usize) -> Option<Id> {
        let s = self.source(part, file)?;
        let node = s.node(start)?;
        let parent = node.parent()?;
        match parent.kind() {
            "method_invocation" if child(parent, "name") == Some(node) => self.call(&s, parent, DEPTH),
            "field_access" if child(parent, "field") == Some(node) => self.field_of(&s, parent, DEPTH),
            _ => None,
        }
    }

    pub fn is_method(&self, id: Id) -> bool {
        self.source(id.0, id.1).is_some_and(|s| s.decl(id.2).is_some_and(|(_, d)| d.kind == Kind::Method))
    }

    /// What the name at this place can mean. Unlike `member`, it also tells several methods with as many parameters.
    pub fn means(&self, part: usize, file: usize, start: usize) -> Means {
        self.meaning(part, file, start).unwrap_or(Means::Unknown)
    }

    fn meaning(&self, part: usize, file: usize, start: usize) -> Option<Means> {
        let s = self.source(part, file)?;
        let node = s.node(start)?;
        let parent = node.parent()?;
        let of = match parent.kind() {
            "method_invocation" if child(parent, "name") == Some(node) => {
                if let Some(id) = self.call(&s, parent, DEPTH) {
                    return Some(Means::Members(vec![id]));
                }
                match child(parent, "object") {
                    Some(object) if self.elsewhere(&s, object) => return Some(Means::NoMember),
                    Some(object) => self.type_of(&s, object, DEPTH).filter(|t| t.1 == 0)?.0,
                    None => match self.owner(&s, parent, s.text(node), DEPTH) {
                        Some(of) => of,
                        // Of a class around it, or of a type that is not here, which knows nothing of this repository.
                        None => {
                            let given = |i: &crate::symbols::extract::Import| i.is_static && (i.wildcard || s.text[i.path.clone()].ends_with(s.text(node)));
                            if s.parsed.imports.iter().any(given) {
                                return None;
                            }
                            let named = |s: Scope| if let Scope::Named(id) = s { Some(id) } else { None };
                            return s.scopes(node).into_iter().map(named).collect::<Option<_>>().map(Means::Of);
                        }
                    },
                }
            }
            "method_reference" if children(parent).last() == Some(&node) => {
                let object = parent.named_child(0).filter(|o| *o != node)?;
                if self.elsewhere(&s, object) {
                    return Some(Means::NoMember);
                }
                self.type_of(&s, object, DEPTH).filter(|t| t.1 == 0)?.0
            }
            // The name of an element of an annotation is a method there.
            "element_value_pair" if child(parent, "key") == Some(node) => return None,
            _ => {
                let mut around = ancestors(node);
                if node.is_error() || around.any(|n| n.is_error()) {
                    return None;
                }
                let import = ancestors(node).find(|n| n.kind() == "import_declaration");
                let last = import.is_some_and(|i| i.child(1).is_some_and(|c| c.kind() == "static") && children(i).first().is_some_and(|p| p.end_byte() == node.end_byte()));
                let package = ancestors(node).any(|n| matches!(n.kind(), "package_declaration" | "scoped_type_identifier"));
                return match node.kind() {
                    _ if last => None,
                    "type_identifier" => Some(Means::NoMember),
                    "identifier" if import.is_some() || package => Some(Means::NoMember),
                    "identifier" if child(parent, "field") == Some(node) => Some(self.field_of(&s, parent, DEPTH).map_or(Means::NoMethod, |id| Means::Members(vec![id]))),
                    "identifier" => Some(self.bare(&s, node).unwrap_or(Means::NoMethod)),
                    _ => None,
                };
            }
        };
        let arguments = child(parent, "arguments").map(|l| children(l).into_iter().filter(|n| !n.kind().ends_with("comment")).count());
        match self.methods(of, s.text(node), arguments) {
            Ok((found, false)) if !found.is_empty() => {
                // The nearest types are first, and what they override is not meant.
                let over = |i: usize, m: &Method| found[..i].iter().any(|n| n.0 != m.0 && n.2 == m.2);
                Some(Means::Members(found.iter().enumerate().filter(|(i, m)| !over(*i, m)).map(|(_, m)| m.1).collect()))
            }
            _ => Some(Means::Of(vec![of])),
        }
    }

    /// What a name without anything before it means, and no call is.
    fn bare(&self, s: &Source, node: Node) -> Option<Means> {
        let name = s.text(node);
        let body = ancestors(node).find(|n| n.kind().ends_with("_body") && n.kind() != "constructor_body")?;
        if let Some(local) = s.local(node).ok()? {
            return body.byte_range().contains(&local.name.start).then_some(Means::NoMember);
        }
        for scope in s.scopes(node) {
            let Scope::Named(id) = scope else { return None };
            if let Some(field) = self.field(id, name, DEPTH).ok()? {
                return Some(Means::Members(vec![field]));
            }
        }
        None
    }

    /// Whether this is the name of a type that the file imports and that is not in the repository.
    fn elsewhere(&self, s: &Source, node: Node) -> bool {
        let name = s.text(node);
        let import = s.parsed.imports.iter().find(|i| !i.wildcard && !i.is_static && s.text[i.path.clone()].rsplit(|b| *b == b'.').next() == Some(name));
        let Some(import) = import.filter(|_| node.kind() == "identifier") else { return false };
        let path: String = String::from_utf8_lossy(&s.text[import.path.clone()]).split_whitespace().collect();
        (matches!(self.variable(s, node, DEPTH), Ok(None)) || like_type(s, node)) && !self.named(name).iter().any(|d| d.1.is_type() && format!("{}.{}", d.3, d.2.join(".")) == path)
    }

    /// The members that a type has from the types above it: `addRole` of `ClientModel extends RoleContainerModel`.
    pub fn inherited(&self, of: &str, name: &str) -> Vec<Id> {
        let types: Vec<_> = declarations(self.symbols, of).into_iter().filter(|f| f.decl.kind.is_type()).collect();
        let [t] = &types[..] else { return vec![] };
        let members = |id: Id| {
            let s = self.source(id.0, id.1);
            s.map_or_else(Vec::new, |s| s.members(id.2, name.as_bytes()).filter(|d| !d.kind.is_type()).map(|d| s.id(d)).collect())
        };
        self.all_above((t.part, t.file, t.decl.name_start)).0.into_iter().flat_map(members).collect()
    }

    /// Whether a call of `asked` can be one of `found`, or the other way round: one of their types is above the other one.
    /// `None` where that is not known.
    pub fn related(&self, asked: Id, found: Id) -> Option<bool> {
        if asked == found {
            return Some(true);
        }
        self.related_types(self.owner_of(asked)?, self.owner_of(found)?)
    }

    /// The type that has a member.
    pub fn owner_of(&self, id: Id) -> Option<Id> {
        let s = self.source(id.0, id.1)?;
        let parent = s.decl(id.2)?.1.parent;
        s.parsed.decls.get(parent as usize).map(|d| s.id(d))
    }

    /// Whether one of two types is above the other one. `None` where that is not known.
    pub fn related_types(&self, a: Id, b: Id) -> Option<bool> {
        let (above_a, sure_a) = self.all_above(a);
        let (above_b, sure_b) = self.all_above(b);
        if above_a.contains(&b) || above_b.contains(&a) {
            return Some(true);
        }
        (sure_a && sure_b).then_some(false)
    }

    /// A type and all types above it, and whether they are all that the repository has.
    fn all_above(&self, id: Id) -> (Vec<Id>, bool) {
        let (mut out, mut sure, mut at) = (vec![id], true, 0);
        while let Some(id) = out.get(at).copied() {
            let above = self.above(id, DEPTH);
            sure &= !above.doubt;
            for t in &above.types {
                if !out.contains(t) {
                    out.push(*t);
                }
            }
            at += 1;
        }
        (out, sure)
    }

    fn above(&self, id: Id, depth: usize) -> Arc<Above> {
        // Not `lazily`: a header can lead back to its own type.
        if let Some(found) = self.above.lock().unwrap().get(&id).and_then(|c| c.get().cloned()) {
            return found;
        }
        let made = Arc::new(self.read_above(id, depth));
        let cell = self.above.lock().unwrap().entry(id).or_default().clone();
        cell.get_or_init(|| made).clone()
    }

    fn read_above(&self, id: Id, depth: usize) -> Above {
        let mut out = Above::default();
        let Some(s) = self.source(id.0, id.1).filter(|_| depth > 0) else { return Above { doubt: true, ..out } };
        let Some((index, _)) = s.decl(id.2) else { return Above { doubt: true, ..out } };
        for r in s.parsed.refs.iter().filter(|r| r.kind == RefKind::Inherit && r.parent == index) {
            let Some(mut node) = s.node(r.name.start) else { continue };
            while let Some(p) = node.parent().filter(|p| p.kind() == "scoped_type_identifier") {
                node = p;
            }
            match self.type_named(&s, node, depth - 1) {
                Some(t) if t != id => {
                    if ancestors(node).any(|n| n.kind() == "superclass") {
                        out.class = Some(t);
                    }
                    out.types.push(t);
                }
                _ if self.named(&s.text[r.name.clone()]).iter().any(|d| d.1.is_type()) => out.doubt = true,
                _ => match SMALL.iter().find(|t| t.0.as_bytes() == &s.text[r.name.clone()]) {
                    Some((_, method)) => out.small.push(method),
                    None => out.external = true,
                },
            }
        }
        out
    }

    /// The type that a type node names.
    fn type_at(&self, s: &Source, node: Node, depth: usize) -> Option<Type> {
        match node.kind() {
            "array_type" => {
                let dims = s.text(child(node, "dimensions")?).iter().filter(|b| **b == b'[').count();
                self.type_at(s, child(node, "element")?, depth).map(|t| Type(t.0, t.1 + dims))
            }
            "generic_type" | "annotated_type" => {
                let of = children(node).into_iter().find(|n| matches!(n.kind(), "type_identifier" | "scoped_type_identifier"))?;
                self.type_at(s, of, depth)
            }
            "type_identifier" | "scoped_type_identifier" => self.type_named(s, node, depth).map(|t| Type(t, 0)),
            _ => None,
        }
    }

    fn type_named(&self, s: &Source, node: Node, depth: usize) -> Option<Id> {
        let depth = depth.checked_sub(1)?;
        let name = s.text(node);
        if matches!(node.kind(), "scoped_type_identifier" | "field_access" | "scoped_identifier") {
            let all = children(node);
            let (outer, last) = (*all.first()?, *all.last()?);
            if let Some(outer) = self.type_named(s, outer, depth) {
                return self.nested(outer, s.text(last), depth).ok()?;
            }
            // With its package.
            let full: String = String::from_utf8_lossy(name).split_whitespace().collect();
            let of = self.named(s.text(last));
            let mut of = of.iter().filter(|d| d.1.is_type() && format!("{}.{}", d.3, d.2.join(".")) == full);
            return of.next().filter(|_| of.next().is_none()).map(|d| d.0);
        }
        // `T` of `<T>`.
        for n in ancestors(node) {
            let given = child(n, "type_parameters").into_iter().flat_map(children);
            if given.filter_map(|p| children(p).into_iter().find(|c| c.kind() == "type_identifier")).any(|p| s.text(p) == name) {
                return None;
            }
        }
        let imported = s.parsed.imports.iter().find(|i| !i.wildcard && !i.is_static && s.text[i.path.clone()].rsplit(|b| *b == b'.').next() == Some(name));
        for scope in s.scopes(node) {
            let Scope::Named(id) = scope else {
                // It can inherit a type of this name.
                if imported.is_some() { continue } else { return None };
            };
            let itself = s.decl(id.2).is_some_and(|(_, d)| &s.text[d.name.clone()] == name);
            if itself {
                return Some(id);
            }
            match self.nested(id, name, depth) {
                Ok(Some(found)) => return Some(found),
                Ok(None) => {}
                Err(()) if imported.is_some() => {}
                Err(()) => return None,
            }
        }
        let all = self.named(name);
        let only = |fits: &dyn Fn(&(Id, Kind, Vec<String>, String)) -> bool| {
            let mut of = all.iter().filter(|d| d.1.is_type() && fits(d));
            (of.next().map(|d| d.0), of.next().is_some())
        };
        let own = |d: &(Id, Kind, Vec<String>, String)| (d.0.0, d.0.1) == s.at && d.2.len() == 1;
        if let (Some(found), _) = only(&own) {
            return Some(found);
        }
        if let Some(i) = imported {
            let path: String = String::from_utf8_lossy(&s.text[i.path.clone()]).split_whitespace().collect();
            let (found, more) = only(&|d| format!("{}.{}", d.3, d.2.join(".")) == path);
            return found.filter(|_| !more);
        }
        let package = s.parsed.package.as_ref().map_or(&b""[..], |p| &s.text[p.clone()]);
        let (found, more) = only(&|d| d.2.len() == 1 && d.3.as_bytes() == package);
        if found.is_some() {
            return found.filter(|_| !more);
        }
        // An import of a whole package that is not here can have this name too.
        let wild = |p: &str| p == "java.lang" || s.parsed.imports.iter().any(|i| i.wildcard && !i.is_static && &s.text[i.path.clone()] == p.as_bytes());
        let (found, more) = only(&|d| wild(&d.3) && d.2.len() == 1 || d.2.len() > 1 && wild(&format!("{}.{}", d.3, d.2[..d.2.len() - 1].join("."))));
        found.filter(|_| !more)
    }

    /// The type of this name in a type, or in one above it.
    fn nested(&self, id: Id, name: &[u8], depth: usize) -> Result<Option<Id>, ()> {
        let depth = depth.checked_sub(1).ok_or(())?;
        let s = self.source(id.0, id.1).ok_or(())?;
        if let Some(d) = s.members(id.2, name).find(|d| d.kind.is_type()) {
            return Ok(Some(s.id(d)));
        }
        let above = self.above(id, depth);
        let mut found = HashSet::new();
        for t in &above.types {
            found.extend(self.nested(*t, name, depth)?);
        }
        match found.len() {
            1 => Ok(found.into_iter().next()),
            // A type that is not here could give one of this name, but then the file would not use the one that is here.
            0 if !above.doubt => Ok(None),
            _ => Err(()),
        }
    }

    /// The field of this name in a type or above it.
    fn field(&self, id: Id, name: &[u8], depth: usize) -> Result<Option<Id>, ()> {
        let depth = depth.checked_sub(1).ok_or(())?;
        let s = self.source(id.0, id.1).ok_or(())?;
        if let Some(d) = s.members(id.2, name).find(|d| matches!(d.kind, Kind::Field | Kind::Constant)) {
            return Ok(Some(s.id(d)));
        }
        let above = self.above(id, depth);
        let mut found = HashSet::new();
        for t in &above.types {
            found.extend(self.field(*t, name, depth)?);
        }
        match found.len() {
            1 => Ok(found.into_iter().next()),
            0 if !above.doubt && !above.external => Ok(None),
            _ => Err(()),
        }
    }

    /// The methods of this name in a type and above it that take this many arguments, or any number without one, from the nearest type on, with the
    /// type of each and those of its parameters; and whether a type above is not here. `Err` in doubt.
    fn methods(&self, id: Id, name: &[u8], arguments: Option<usize>) -> Result<(Vec<Method>, bool), ()> {
        let mut found = Vec::new();
        let (mut all, mut at, mut external) = (vec![id], 0, false);
        while let Some(t) = all.get(at).copied() {
            at += 1;
            let s = self.source(t.0, t.1).ok_or(())?;
            for d in s.members(t.2, name).filter(|d| d.kind.is_callable() && d.kind != Kind::Constructor) {
                let node = s.node(d.name.start).and_then(|n| n.parent()).ok_or(())?;
                // An annotation has `int size();`.
                let given = parameters(node);
                let spread = given.last().is_some_and(|p| p.kind() == "spread_parameter");
                if arguments.is_none_or(|n| given.len() == n || (spread && n + 1 >= given.len())) {
                    let kind = |p: &Node| self.erased(&s, *p);
                    found.push((t, s.id(d), given.iter().map(kind).collect()));
                }
            }
            // What the compiler adds to an enum and to a record.
            let own = s.decl(t.2).map(|(_, d)| d.kind);
            let added: [&[u8]; 7] = [b"values", b"valueOf", b"name", b"ordinal", b"compareTo", b"getDeclaringClass", b"describeConstable"];
            if own == Some(Kind::Enum) && added.contains(&name) {
                return Err(());
            }
            if own == Some(Kind::Record) && arguments.is_none_or(|n| n == 0) && !found.iter().any(|f: &Method| f.0 == t) {
                found.extend(s.members(t.2, name).find(|d| d.kind == Kind::Field).map(|d| (t, s.id(d), vec![])));
            }
            let above = self.above(t, DEPTH);
            if above.doubt {
                return Err(());
            }
            external |= above.external || above.small.iter().any(|m| m.as_bytes() == name);
            for t in &above.types {
                if !all.contains(t) {
                    all.push(*t);
                }
            }
        }
        Ok((found, external))
    }

    /// The type of a parameter in a form that is equal for equal types, without what is generic: `List<T>` and `List<String>`.
    fn erased(&self, s: &Source, parameter: Node) -> Vec<u8> {
        // `String...` is `String[]`.
        let mut dims = usize::from(parameter.kind() == "spread_parameter");
        let Some(mut node) = parameter_type(parameter) else { return vec![] };
        dims += child(parameter, "dimensions").map_or(0, |d| s.text(d).iter().filter(|b| **b == b'[').count());
        loop {
            node = match node.kind() {
                "array_type" => {
                    dims += child(node, "dimensions").map_or(0, |d| s.text(d).iter().filter(|b| **b == b'[').count());
                    child(node, "element").unwrap_or(node)
                }
                "generic_type" | "annotated_type" => match children(node).into_iter().find(|n| matches!(n.kind(), "type_identifier" | "scoped_type_identifier")) {
                    Some(of) => of,
                    None => break,
                },
                _ => break,
            };
        }
        let text: Vec<u8> = s.text(node).iter().filter(|b| !b.is_ascii_whitespace()).copied().collect();
        let mut out = match self.type_named(s, node, DEPTH).filter(|_| node.kind().ends_with("type_identifier")) {
            Some(id) => format!("{id:?}").into_bytes(),
            // The name with its package, as far as the file says it.
            None => {
                let import = s.parsed.imports.iter().find(|i| !i.wildcard && !i.is_static && s.text[i.path.clone()].rsplit(|b| *b == b'.').next() == Some(&text[..]));
                import.map_or(text, |i| s.text[i.path.clone()].iter().filter(|b| !b.is_ascii_whitespace()).copied().collect())
            }
        };
        out.extend(b"[]".repeat(dims));
        out
    }

    /// The method that a call with this many arguments means. `Err` in doubt.
    fn method(&self, id: Id, name: &[u8], arguments: usize) -> Result<Option<Id>, ()> {
        let (found, external) = self.methods(id, name, Some(arguments))?;
        let Some((of, first, parameters)) = found.first().cloned() else {
            return if external { Err(()) } else { Ok(None) };
        };
        // What stands above can be overridden here. Another method with as many parameters leaves a doubt.
        let over = self.all_above(of).0;
        let same = |f: &Method| f.1 == first || (f.0 != of && f.2 == parameters && over.contains(&f.0));
        // And so does a type that is not here, unless there is nothing to choose.
        if !found.iter().all(same) || (external && arguments > 0) {
            return Err(());
        }
        Ok(Some(first))
    }

    /// The type of a parameter of a lambda without types, by the method that takes the lambda.
    fn lambda(&self, s: &Source, lambda: Node, index: usize, depth: usize) -> Option<Type> {
        let depth = depth.checked_sub(1)?;
        let list = lambda.parent()?;
        let interface = |s: &Source, node: Node| -> Option<Type> {
            let name = match node.kind() {
                "generic_type" => children(node).into_iter().next()?,
                _ => node,
            };
            if let Some(of) = self.type_named(s, name, depth) {
                return self.takes(of, index, depth);
            }
            // Those of `java.util.function` say it with their arguments.
            let at = match s.text(name) {
                b"Consumer" | b"Function" | b"Predicate" | b"UnaryOperator" | b"ToIntFunction" | b"ToLongFunction" if index == 0 => 0,
                b"BinaryOperator" if index < 2 => 0,
                b"BiConsumer" | b"BiFunction" | b"BiPredicate" if index < 2 => index,
                _ => return None,
            };
            let given = children(children(node).into_iter().find(|n| n.kind() == "type_arguments")?).into_iter().nth(at)?;
            // `? super T`
            let given = if given.kind() == "wildcard" { *children(given).last()? } else { given };
            self.type_at(s, given, depth)
        };
        match list.kind() {
            "variable_declarator" => return interface(s, child(list.parent()?, "type")?),
            "cast_expression" => return interface(s, child(list, "type")?),
            "argument_list" => {}
            _ => return None,
        }
        let call = list.parent().filter(|c| c.kind() == "method_invocation")?;
        let all: Vec<Node> = children(list).into_iter().filter(|n| !n.kind().ends_with("comment")).collect();
        let at = all.iter().position(|n| *n == lambda)?;
        let name = s.text(child(call, "name")?);
        let of = match child(call, "object") {
            Some(object) => self.type_of(s, object, depth).filter(|t| t.1 == 0)?.0,
            None => self.owner(s, call, name, depth)?,
        };
        // Several can take it, when they agree.
        let mut found = None;
        for (_, id, _) in self.methods(of, name, Some(all.len())).ok()?.0 {
            let s = self.source(id.0, id.1)?;
            let node = s.node(id.2)?.parent()?;
            let t = interface(&s, parameter_type(*parameters(node).get(at)?)?)?;
            if found.is_some_and(|f| f != t) {
                return None;
            }
            found = Some(t);
        }
        found
    }

    /// The type of a parameter of the only abstract method of an interface.
    fn takes(&self, id: Id, index: usize, depth: usize) -> Option<Type> {
        let (all, sure) = self.all_above(id);
        let mut found = None;
        for t in all {
            let s = self.source(t.0, t.1).filter(|_| sure)?;
            let (at, d) = s.decl(t.2)?;
            if d.kind != Kind::Interface || self.above(t, depth).external && self.above(t, depth).types.is_empty() && t != id {
                return None;
            }
            for d in s.parsed.decls.iter().filter(|d| d.parent == at && d.kind == Kind::Method && d.flags & BODY == 0) {
                if found.replace(s.id(d)).is_some() {
                    return None;
                }
            }
        }
        let id: Id = found?;
        let s = self.source(id.0, id.1)?;
        self.type_at(&s, parameter_type(*parameters(s.node(id.2)?.parent()?).get(index)?)?, depth)
    }

    /// The class whose method a call without an object means: the innermost one that has a method of this name.
    fn owner(&self, s: &Source, node: Node, name: &[u8], depth: usize) -> Option<Id> {
        for scope in s.scopes(node) {
            let Scope::Named(id) = scope else { return None };
            let (all, sure) = self.all_above(id);
            if all.iter().any(|t| self.source(t.0, t.1).is_some_and(|s| s.members(t.2, name).any(|d| d.kind.is_callable()))) {
                return Some(id);
            }
            if !sure || all.iter().any(|t| self.above(*t, depth).external) {
                return None;
            }
        }
        None
    }

    fn call(&self, s: &Source, node: Node, depth: usize) -> Option<Id> {
        let depth = depth.checked_sub(1)?;
        let name = s.text(child(node, "name")?);
        let list = child(node, "arguments")?;
        let arguments = children(list).into_iter().filter(|n| !n.kind().ends_with("comment")).count();
        if let Some(object) = child(node, "object") {
            let Type(of, 0) = self.type_of(s, object, depth)? else { return None };
            return self.method(of, name, arguments).ok()?;
        }
        self.method(self.owner(s, node, name, depth)?, name, arguments).ok()?
    }

    fn field_of(&self, s: &Source, node: Node, depth: usize) -> Option<Id> {
        let Type(of, 0) = self.type_of(s, child(node, "object")?, depth.checked_sub(1)?)? else { return None };
        self.field(of, s.text(child(node, "field")?), depth).ok()?
    }

    /// The type that the declaration of a field or of a method gives it.
    fn declared(&self, id: Id, depth: usize) -> Option<Type> {
        let s = self.source(id.0, id.1)?;
        let (_, d) = s.decl(id.2)?;
        let node = s.node(d.name.start)?.parent()?;
        if node.kind() == "enum_constant" {
            return s.parsed.decls.get(d.parent as usize).map(|d| Type(s.id(d), 0));
        }
        let of = if node.kind() == "variable_declarator" { node.parent()? } else { node };
        if child(node, "dimensions").is_some() {
            return None;
        }
        self.type_at(&s, child(of, "type")?, depth)
    }

    fn variable(&self, s: &Source, node: Node, depth: usize) -> Result<Option<Type>, ()> {
        let name = s.text(node);
        let local = s.local(node)?;
        // The classes between a variable and its use can have a field of this name.
        let limit = local.map(|l| l.name.start);
        let mut n = node;
        while let Some(parent) = n.parent() {
            if limit.is_some_and(|l| n.byte_range().contains(&l)) {
                break;
            }
            if n.kind().ends_with("_body") && n.kind() != "constructor_body" {
                let id = child(parent, "name").filter(|_| parent.kind() != "enum_constant").and_then(|n| s.decl(n.start_byte())).map(|(_, d)| s.id(d));
                let id = id.ok_or(())?;
                match self.field(id, name, depth) {
                    Ok(Some(f)) => return self.declared(f, depth).ok_or(()).map(Some),
                    Ok(None) => {}
                    // A type that is not here seldom has a field for its heirs, but it can.
                    Err(()) => return Err(()),
                }
            }
            n = parent;
        }
        let Some(local) = local else { return Ok(None) };
        let name = s.node(local.name.start).ok_or(())?;
        let mut of = name.parent().ok_or(())?;
        let mut value = None;
        if of.kind() == "variable_declarator" {
            if child(of, "dimensions").is_some() {
                return Err(());
            }
            value = child(of, "value");
            of = of.parent().ok_or(())?;
        }
        if matches!(of.kind(), "lambda_expression" | "inferred_parameters") {
            let index = if of.kind() == "lambda_expression" { 0 } else { children(of).iter().position(|n| *n == name).ok_or(())? };
            let lambda = if of.kind() == "lambda_expression" { of } else { of.parent().ok_or(())? };
            return self.lambda(s, lambda, index, depth).ok_or(()).map(Some);
        }
        let given = match of.kind() {
            "formal_parameter" | "local_variable_declaration" | "enhanced_for_statement" | "resource" => child(of, "type"),
            "instanceof_expression" => child(of, "right"),
            "type_pattern" | "record_pattern_component" => children(of).into_iter().find(|n| n.kind() != "identifier"),
            _ => None,
        };
        let given = given.ok_or(())?;
        let value = value.or_else(|| child(of, "value").filter(|_| of.kind() == "resource"));
        let found = if s.text(given) == b"var" { value.and_then(|v| self.type_of(s, v, depth)) } else { self.type_at(s, given, depth) };
        found.ok_or(()).map(Some)
    }

    fn type_of(&self, s: &Source, node: Node, depth: usize) -> Option<Type> {
        let depth = depth.checked_sub(1)?;
        match node.kind() {
            "identifier" => match self.variable(s, node, depth) {
                Ok(Some(t)) => Some(t),
                // `Shop.open()`
                Ok(None) => self.type_named(s, node, depth).map(|t| Type(t, 0)),
                Err(()) if like_type(s, node) => self.type_named(s, node, depth).map(|t| Type(t, 0)),
                Err(()) => None,
            },
            "this" => match s.scopes(node).into_iter().next()? {
                Scope::Named(id) => Some(Type(id, 0)),
                Scope::Unnamed => None,
            },
            "super" => match s.scopes(node).into_iter().next()? {
                Scope::Named(id) => self.above(id, depth).class.map(|t| Type(t, 0)),
                Scope::Unnamed => None,
            },
            "parenthesized_expression" => self.type_of(s, *children(node).last()?, depth),
            "method_invocation" => self.declared(self.call(s, node, depth)?, depth),
            "field_access" => match self.field_of(s, node, depth) {
                Some(f) => self.declared(f, depth),
                None => self.type_named(s, node, depth).map(|t| Type(t, 0)),
            },
            "cast_expression" | "object_creation_expression" => self.type_at(s, child(node, "type")?, depth),
            "array_access" => self.type_of(s, child(node, "array")?, depth).filter(|t| t.1 > 0).map(|t| Type(t.0, t.1 - 1)),
            "ternary_expression" => {
                let of = |name| self.type_of(s, child(node, name)?, depth);
                of("consequence").filter(|t| of("alternative") == Some(*t))
            }
            _ => None,
        }
    }
}
