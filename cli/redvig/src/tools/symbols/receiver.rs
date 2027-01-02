//! Which declaration a member of Java means, by the type of what stands before it: `session.realms().getRealmByName()`.
//!
//! The types come from the declarations of variables, fields, and methods, with what stands in their `<…>`. Of the JDK, the
//! types that hold others are known: `flows.stream().filter(flow -> flow.getAlias())`. Whatever leaves a doubt has no
//! answer: specs/cli/symbols.md, § Which declaration.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

use tree_sitter::{Node, Tree};

use super::declarations;
use jdk::Jdk;
use crate::symbols::Symbols;
use crate::symbols::extract::{Decl, Extractor, Parsed};
use crate::symbols::languages::{self, LANGUAGES};
use crate::symbols::table::{BODY, Kind, NONE, PRIVATE, RefKind};

mod jdk;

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

/// A type, of how many dimensions the array of it is, and what stands in its `<…>`, as far as it is known.
#[derive(Clone, PartialEq)]
struct Type {
    of: Head,
    dims: usize,
    args: Vec<Option<Type>>,
}

#[derive(Clone, Copy, PartialEq)]
enum Head {
    Here(Id),
    /// A parameter of a generic type or method: where its name stands.
    Var(Id),
    Jdk(Jdk),
    /// Another one that is not of the repository.
    Outside,
    /// One of those that nothing can extend: `String`.
    Final,
    /// `?`
    Any,
}

impl From<Head> for Type {
    fn from(of: Head) -> Type {
        Type { of, dims: 0, args: vec![] }
    }
}

impl Type {
    fn here(id: Id) -> Type {
        Head::Here(id).into()
    }

    /// The type without the parameters that are given here. `None` when it is one that is not known.
    fn fill(&self, given: &Given) -> Option<Type> {
        if let Head::Var(v) = self.of {
            let mut t = given.iter().find(|g| g.0 == v)?.1.clone()?;
            t.dims += self.dims;
            return Some(t);
        }
        Some(Type { args: self.args.iter().map(|a| a.as_ref().and_then(|a| a.fill(given))).collect(), ..*self })
    }

    fn arg(&self, i: usize) -> Option<Type> {
        self.args.get(i).cloned().flatten()
    }
}

fn mentions(t: &Type, v: Id) -> bool {
    t.of == Head::Var(v) || t.args.iter().flatten().any(|t| mentions(t, v))
}

/// What the parameters of generic types and methods are.
type Given = Vec<(Id, Option<Type>)>;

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

/// What the compiler adds to an enum.
const ENUM: [&[u8]; 7] = [b"values", b"valueOf", b"name", b"ordinal", b"compareTo", b"getDeclaringClass", b"describeConstable"];

/// The methods of every type.
pub const OBJECT: [&str; 9] = ["equals", "hashCode", "toString", "getClass", "clone", "finalize", "wait", "notify", "notifyAll"];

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
    /// A member of a type of the JDK, which a type of the repository can override.
    Outside,
    Unknown,
}

/// What encloses a place, from the inside out.
enum Scope<'t> {
    Named(Id),
    /// The body of an anonymous class with the type that it extends, or of a constant.
    Unnamed(Node<'t>, Option<Node<'t>>),
}

/// A method: the type that has it, itself, and the types of its parameters.
type Method = (Id, Id, Vec<Vec<u8>>);

type Lazy<K, V> = Mutex<HashMap<K, Arc<OnceLock<V>>>>;

pub struct Types<'a> {
    symbols: &'a Symbols,
    sources: Lazy<(usize, usize), Option<Arc<Source>>>,
    above: Lazy<Id, Arc<Above>>,
    supers: Lazy<Id, Arc<Vec<Type>>>,
    /// How the packages of the repository begin, and all of them.
    own: OnceLock<(HashSet<String>, HashSet<String>)>,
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

/// The declarations of a kind in the body of a class.
fn members_of<'t>(body: Node<'t>, kind: &str) -> Vec<Node<'t>> {
    children(body).into_iter().filter(|n| n.kind() == kind).collect()
}

fn arguments(list: Node) -> Vec<Node> {
    children(list).into_iter().filter(|n| !n.kind().ends_with("comment")).collect()
}

/// The names in the `<…>` of a declaration.
fn type_parameters(declaration: Node) -> Vec<Node> {
    let all = child(declaration, "type_parameters").map(children).unwrap_or_default();
    all.into_iter().filter_map(|p| children(p).into_iter().find(|c| matches!(c.kind(), "type_identifier" | "identifier"))).collect()
}

/// The parameter of a generic around a node that has its name.
fn parameter_named<'t>(s: &Source, node: Node<'t>) -> Option<Node<'t>> {
    let name = s.text(node);
    ancestors(node).find_map(|n| type_parameters(n).into_iter().find(|p| s.text(*p) == name))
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
            "binary_expression" if child(p, "operator").is_some_and(|o| o.kind() == if when { "&&" } else { "||" }) => {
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

    /// The members that a type below this one has from it: a private one is not inherited.
    fn given_down<'s>(&'s self, of: usize, name: &'s [u8]) -> impl Iterator<Item = &'s Decl> {
        self.members(of, name).filter(|d| d.flags & PRIVATE == 0)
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
    fn scopes<'t>(&self, node: Node<'t>) -> Vec<Scope<'t>> {
        let mut out = Vec::new();
        let mut n = node;
        while let Some(parent) = n.parent() {
            if matches!(n.kind(), "class_body" | "interface_body" | "enum_body" | "annotation_type_body") {
                let name = child(parent, "name").filter(|_| parent.kind() != "enum_constant");
                let named = name.and_then(|n| self.decl(n.start_byte()));
                let of = child(parent, "type").filter(|_| parent.kind() == "object_creation_expression");
                out.push(named.map_or(Scope::Unnamed(n, of), |(_, d)| Scope::Named(self.id(d))));
            }
            n = parent;
        }
        out
    }
}

impl<'a> Types<'a> {
    pub fn new(symbols: &'a Symbols) -> Types<'a> {
        Types { symbols, sources: Lazy::default(), above: Lazy::default(), supers: Lazy::default(), own: OnceLock::new(), named: Lazy::default() }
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
            "field_access" if child(parent, "field") == Some(node) => self.field_of(&s, parent, DEPTH).map(|f| f.1),
            _ => None,
        }
    }

    pub fn is_method(&self, id: Id) -> bool {
        self.source(id.0, id.1).is_some_and(|s| s.decl(id.2).is_some_and(|(_, d)| d.kind == Kind::Method))
    }

    /// Whether the member at this place is called on a type that is below one of these: then it can be theirs.
    pub fn is_below(&self, (part, file, start): (usize, usize, usize), owners: &[Id]) -> bool {
        let of = || {
            let s = self.source(part, file)?;
            let call = s.node(start)?.parent().filter(|p| p.kind() == "method_invocation")?;
            match self.receiver(&s, call, DEPTH)?.of {
                Head::Here(id) => Some(self.all_above(id).0.iter().any(|t| owners.contains(t))),
                _ => None,
            }
        };
        of().unwrap_or(false)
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
                    Some(object) => match self.head_of(&s, object)? {
                        Ok(of) => of,
                        Err(means) => return Some(means),
                    },
                    None => match self.owner(&s, parent, s.text(node), DEPTH) {
                        Some(of) => of,
                        // Of a class around it, or of a type that is not here, which knows nothing of this repository.
                        None => {
                            match self.imported(&s, s.text(node)) {
                                Some(Ok(id)) => id,
                                Some(Err(())) => return Some(Means::NoMember),
                                None if s.parsed.imports.iter().any(|i| i.is_static && i.wildcard) => return None,
                                None => {
                                    let named = |s: Scope| if let Scope::Named(id) = s { Some(id) } else { None };
                                    return s.scopes(node).into_iter().map(named).collect::<Option<_>>().map(Means::Of);
                                }
                            }
                        }
                    },
                }
            }
            "method_reference" if children(parent).last() == Some(&node) => {
                let object = parent.named_child(0).filter(|o| *o != node)?;
                if self.elsewhere(&s, object) {
                    return Some(Means::NoMember);
                }
                match self.head_of(&s, object)? {
                    Ok(of) => of,
                    Err(means) => return Some(means),
                }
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
                    "identifier" if child(parent, "field") == Some(node) => Some(self.field_of(&s, parent, DEPTH).map_or(Means::NoMethod, |f| Means::Members(vec![f.1]))),
                    "identifier" => Some(self.bare(&s, node).unwrap_or(Means::NoMethod)),
                    _ => None,
                };
            }
        };
        let arguments = child(parent, "arguments").map(|l| children(l).into_iter().filter(|n| !n.kind().ends_with("comment")).count());
        match self.methods(of, s.text(node), arguments) {
            Ok((found, false)) if !found.is_empty() => {
                Some(Means::Members(self.not_overridden(&found).iter().map(|m| m.1).collect()))
            }
            _ => Some(Means::Of(vec![of])),
        }
    }

    /// The type of what stands before a member, or what the member is without one that is here.
    fn head_of(&self, s: &Source, object: Node) -> Option<Result<Id, Means>> {
        let Some(t) = self.type_of(s, object, DEPTH).and_then(|t| self.solid(t, DEPTH)) else {
            // `Math.max()`
            let of_type = object.kind() == "identifier" && (matches!(self.variable(s, object, DEPTH), Ok(None)) || like_type(s, object));
            return (of_type && self.outside(s, object).is_some()).then_some(Err(Means::Outside));
        };
        match t.of {
            _ if t.dims > 0 => Some(Err(Means::NoMember)),
            Head::Final | Head::Jdk(Jdk::Class | Jdk::Optional) => Some(Err(Means::NoMember)),
            Head::Here(id) => Some(Ok(id)),
            Head::Jdk(_) | Head::Outside => Some(Err(Means::Outside)),
            Head::Var(_) | Head::Any => None,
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

    /// Whether nothing of a type comes from elsewhere, so that no member of a type of the JDK can be one of it.
    pub fn only_here(&self, id: Id, name: &str) -> bool {
        let (all, sure) = self.all_above(id);
        sure && all.into_iter().all(|t| {
            let above = self.above(t, DEPTH);
            !above.external && !above.small.contains(&name)
        })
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
                self.type_at(s, child(node, "element")?, depth).map(|t| Type { dims: t.dims + dims, ..t })
            }
            "generic_type" => {
                let all = children(node);
                let of = all.iter().find(|n| matches!(n.kind(), "type_identifier" | "scoped_type_identifier"))?;
                let given = all.iter().find(|n| n.kind() == "type_arguments").map(|n| children(*n)).unwrap_or_default();
                let arg = |n: &Node| match n.kind() {
                    // `? super T` takes a `T`, and nobody can call a member of what it gives.
                    "wildcard" => match children(*n).into_iter().rfind(|c| !c.kind().ends_with("annotation")) {
                        Some(of) => self.type_at(s, of, depth),
                        None => Some(Head::Any.into()),
                    },
                    _ => self.type_at(s, *n, depth),
                };
                let mut args: Vec<_> = given.iter().filter(|n| !n.kind().ends_with("comment")).map(arg).collect();
                if args.is_empty() {
                    args.push(None);
                }
                self.type_at(s, *of, depth).map(|t| Type { args, ..t })
            }
            "annotated_type" => {
                let of = children(node).into_iter().find(|n| matches!(n.kind(), "type_identifier" | "scoped_type_identifier"))?;
                self.type_at(s, of, depth)
            }
            "type_identifier" | "scoped_type_identifier" => {
                if let Some(v) = parameter_named(s, node) {
                    return Some(Head::Var((s.at.0, s.at.1, v.start_byte())).into());
                }
                self.type_named(s, node, depth).map(Type::here).or_else(|| self.outside(s, node).map(Type::from))
            }
            "integral_type" | "floating_point_type" | "boolean_type" => Some(Head::Final.into()),
            _ => None,
        }
    }

    /// The type of the JDK that a node names, when the repository has none that it can be.
    fn outside(&self, s: &Source, node: Node) -> Option<Head> {
        let name: String = String::from_utf8_lossy(s.text(node)).split_whitespace().collect();
        let (first, rest) = name.find('.').map_or((&name[..], ""), |i| name.split_at(i));
        let import = s.parsed.imports.iter().find(|i| !i.wildcard && !i.is_static && s.text[i.path.clone()].rsplit(|b| *b == b'.').next() == Some(first.as_bytes()));
        let path = if let Some(i) = import {
            let path: String = String::from_utf8_lossy(&s.text[i.path.clone()]).split_whitespace().collect();
            path + rest
        } else if first.starts_with(|c: char| c.is_ascii_lowercase()) {
            name.clone()
        } else {
            // Any package that is imported as a whole can have it, and the own one: so no type here has this name.
            if self.named(first.as_bytes()).iter().any(|d| d.1.is_type()) {
                return None;
            }
            let of = |p: &str| format!("{p}.{name}");
            let wild = s.parsed.imports.iter().filter(|i| i.wildcard && !i.is_static).map(|i| of(&String::from_utf8_lossy(&s.text[i.path.clone()])));
            let mut all = wild.filter(|p| jdk::of(p).is_some());
            all.next().or_else(|| jdk::LANG.contains(&first).then(|| of("java.lang")))?
        };
        if !self.is_foreign(&path) {
            return None;
        }
        let last = path.rsplit('.').next()?;
        if self.named(last.as_bytes()).iter().any(|d| d.1.is_type() && format!("{}.{}", d.3, d.2.join(".")) == path) {
            return None;
        }
        let last = path.strip_prefix("java.lang.").is_some_and(|n| jdk::FINAL.contains(&n));
        Some(jdk::of(&path).map_or(if last { Head::Final } else { Head::Outside }, Head::Jdk))
    }

    /// The parameters of a generic type or of a generic method, by the name of what has them.
    fn parameters_of(&self, id: Id) -> Vec<Id> {
        let Some(s) = self.source(id.0, id.1) else { return vec![] };
        let Some(node) = s.node(id.2).and_then(|n| n.parent()) else { return vec![] };
        type_parameters(node).into_iter().map(|n| (id.0, id.1, n.start_byte())).collect()
    }

    /// A type as its own members see it: `Shop<T>` in `class Shop<T>`.
    fn own(&self, id: Id) -> Type {
        Type { args: self.parameters_of(id).into_iter().map(|v| Some(Head::Var(v).into())).collect(), ..Type::here(id) }
    }

    /// A parameter of a generic is known by what it extends.
    fn solid(&self, t: Type, depth: usize) -> Option<Type> {
        let (mut t, mut depth) = (t, depth);
        while let Head::Var(v) = t.of {
            depth = depth.checked_sub(1)?;
            let s = self.source(v.0, v.1)?;
            let bound = children(s.node(v.2)?.parent()?).into_iter().find(|n| n.kind() == "type_bound");
            let Some(bound) = bound else { return Some(Type { dims: t.dims, ..Head::Outside.into() }) };
            let [of] = &children(bound)[..] else { return None };
            let of = self.type_at(&s, *of, depth)?;
            t = Type { dims: t.dims + of.dims, ..of };
        }
        Some(t)
    }

    /// The direct supertypes with what stands in their `<…>`.
    fn supers(&self, id: Id) -> Arc<Vec<Type>> {
        lazily(&self.supers, id, || {
            let Some(s) = self.source(id.0, id.1) else { return Arc::default() };
            let Some((index, _)) = s.decl(id.2) else { return Arc::default() };
            let all = s.parsed.refs.iter().filter(|r| r.kind == RefKind::Inherit && r.parent == index);
            let of = all.filter_map(|r| {
                let mut node = s.node(r.name.start)?;
                while let Some(p) = node.parent().filter(|p| matches!(p.kind(), "scoped_type_identifier" | "generic_type")) {
                    node = p;
                }
                self.type_at(&s, node, DEPTH)
            });
            Arc::new(of.collect())
        })
    }

    /// The types above one, from itself on, each with what stands in its `<…>`, until one fits.
    fn seen_as(&self, t: &Type, fits: impl Fn(&Type) -> bool) -> Option<Type> {
        let (mut all, mut at) = (vec![t.clone()], 0);
        while let Some(t) = all.get(at).cloned() {
            at += 1;
            if fits(&t) {
                return Some(t);
            }
            let Head::Here(id) = t.of else { continue };
            let given = self.given(&t);
            for up in self.supers(id).iter().filter_map(|u| u.fill(&given)) {
                if !all.iter().any(|a| a.of == up.of) {
                    all.push(up);
                }
            }
        }
        None
    }

    fn given(&self, t: &Type) -> Given {
        let Head::Here(id) = t.of else { return vec![] };
        let value = |v: Id, i: usize| match t.arg(i) {
            // So is one without any `<…>`.
            _ if t.args.is_empty() => self.solid(Head::Var(v).into(), DEPTH),
            // `Shop<?>` is a shop of what its parameter extends.
            Some(Type { of: Head::Any, .. }) => self.solid(Head::Var(v).into(), DEPTH),
            other => other,
        };
        self.parameters_of(id).into_iter().enumerate().map(|(i, v)| (v, value(v, i))).collect()
    }

    /// What the parameters of the type that has a member are, where the member is asked of `t`.
    fn given_to(&self, t: &Type, member: Id) -> Given {
        let owner = self.owner_of(member).map(Head::Here);
        owner.and_then(|o| self.seen_as(t, |t| t.of == o)).map(|t| self.given(&t)).unwrap_or_default()
    }

    /// The type of a field or of what a method gives, where it is asked of `t`.
    fn member_type(&self, t: &Type, member: Id, more: Given, depth: usize) -> Option<Type> {
        let mut given = self.given_to(t, member);
        given.extend(more);
        self.declared(member, depth)?.fill(&given)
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
            let of = of.iter().filter(|d| d.1.is_type() && format!("{}.{}", d.3, d.2.join(".")) == full);
            return self.seen_from(s, of.map(|d| d.0).collect());
        }
        if parameter_named(s, node).is_some() {
            return None;
        }
        let imported = s.parsed.imports.iter().find(|i| !i.wildcard && !i.is_static && s.text[i.path.clone()].rsplit(|b| *b == b'.').next() == Some(name));
        for scope in s.scopes(node) {
            let Scope::Named(id) = scope else {
                // It can inherit a type of this name.
                if imported.is_some() || !self.is_nested(name) { continue } else { return None };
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
            let of: Vec<Id> = all.iter().filter(|d| d.1.is_type() && fits(d)).map(|d| d.0).collect();
            (!of.is_empty(), self.seen_from(s, of))
        };
        let own = |d: &(Id, Kind, Vec<String>, String)| (d.0.0, d.0.1) == s.at && d.2.len() == 1;
        if let (_, Some(found)) = only(&own) {
            return Some(found);
        }
        if let Some(i) = imported {
            let path: String = String::from_utf8_lossy(&s.text[i.path.clone()]).split_whitespace().collect();
            return only(&|d| format!("{}.{}", d.3, d.2.join(".")) == path).1;
        }
        let package = s.parsed.package.as_ref().map_or(&b""[..], |p| &s.text[p.clone()]);
        if let (true, found) = only(&|d| d.2.len() == 1 && d.3.as_bytes() == package) {
            return found;
        }
        // An import of a whole package that is not here can have this name too.
        let wild = |p: &str| p == "java.lang" || s.parsed.imports.iter().any(|i| i.wildcard && !i.is_static && &s.text[i.path.clone()] == p.as_bytes());
        only(&|d| wild(&d.3) && d.2.len() == 1 || d.2.len() > 1 && wild(&format!("{}.{}", d.3, d.2[..d.2.len() - 1].join(".")))).1
    }

    /// The one of several types with the same full name that a file sees: that of its own module, and else none that is only
    /// for the tests of another module.
    fn seen_from(&self, s: &Source, mut all: Vec<Id>) -> Option<Id> {
        if all.len() > 1 {
            let path = |part: usize, file: usize| String::from_utf8_lossy(&self.symbols.parts[part].path(file)).into_owned();
            let module = |p: String| p.find("/src/").map(|i| p[..i].to_string());
            let own = module(path(s.at.0, s.at.1));
            let near: Vec<Id> = all.iter().filter(|id| own.is_some() && module(path(id.0, id.1)) == own).copied().collect();
            if near.is_empty() {
                all.retain(|id| path(id.0, id.1).split_once("/src/").is_none_or(|p| p.1.starts_with("main/")));
            } else {
                all = near;
            }
        }
        if let [one] = all[..] { Some(one) } else { None }
    }

    /// Whether a type of this name is in another type.
    fn is_nested(&self, name: &[u8]) -> bool {
        self.named(name).iter().any(|d| d.1.is_type() && d.2.len() > 1)
    }

    /// The type of this name in a type, or in one above it.
    fn nested(&self, id: Id, name: &[u8], depth: usize) -> Result<Option<Id>, ()> {
        // Then no doubt about the types above matters.
        if !self.is_nested(name) {
            return Ok(None);
        }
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
        let s = self.source(id.0, id.1).ok_or(())?;
        if let Some(d) = s.members(id.2, name).find(|d| matches!(d.kind, Kind::Field | Kind::Constant)) {
            return Ok(Some(s.id(d)));
        }
        self.field_above(id, name, depth)
    }

    /// The field that a type has from those above it.
    fn field_above(&self, id: Id, name: &[u8], depth: usize) -> Result<Option<Id>, ()> {
        let depth = depth.checked_sub(1).ok_or(())?;
        let above = self.above(id, depth);
        let mut found = HashSet::new();
        for t in &above.types {
            found.extend(self.field_given(*t, name, depth)?);
        }
        match found.len() {
            1 => Ok(found.into_iter().next()),
            0 if !above.doubt && !above.external => Ok(None),
            _ => Err(()),
        }
    }

    /// The field that a type gives to those below it.
    fn field_given(&self, id: Id, name: &[u8], depth: usize) -> Result<Option<Id>, ()> {
        let s = self.source(id.0, id.1).ok_or(())?;
        match s.given_down(id.2, name).find(|d| matches!(d.kind, Kind::Field | Kind::Constant)) {
            Some(d) => Ok(Some(s.id(d))),
            None => self.field_above(id, name, depth),
        }
    }

    /// The methods of this name in a type and above it that take this many arguments, or any number without one, from the nearest type on, with the
    /// type of each and those of its parameters; and whether a type above is not here. `Err` in doubt.
    fn methods(&self, id: Id, name: &[u8], arguments: Option<usize>) -> Result<(Vec<Method>, bool), ()> {
        let mut found = Vec::new();
        // The superclasses come first: what they have is meant, and not the same of an interface.
        let (mut all, mut at, mut external) = (vec![id], 0, false);
        while let Some(up) = all.last().and_then(|t| self.above(*t, DEPTH).class).filter(|t| !all.contains(t)) {
            all.push(up);
        }
        while let Some(t) = all.get(at).copied() {
            at += 1;
            let s = self.source(t.0, t.1).ok_or(())?;
            for d in s.members(t.2, name).filter(|d| d.kind.is_callable() && d.kind != Kind::Constructor && (t == id || d.flags & PRIVATE == 0)) {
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
            if own == Some(Kind::Enum) && ENUM.contains(&name) {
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

    /// The methods that a call can mean: without those that another one of them overrides, or that a class has from an interface
    /// and from its superclass too.
    fn not_overridden<'m>(&self, found: &'m [Method]) -> Vec<&'m Method> {
        found.iter().enumerate().filter(|(i, m)| !found[..*i].iter().any(|n| self.overrides(n, m))).map(|(_, m)| m).collect()
    }

    fn overrides(&self, n: &Method, m: &Method) -> bool {
        n.0 != m.0 && n.2 == m.2 && (self.all_above(n.0).0.contains(&m.0) || !self.is_interface(n.0) && self.is_interface(m.0))
    }

    fn is_interface(&self, id: Id) -> bool {
        self.source(id.0, id.1).is_some_and(|s| s.decl(id.2).is_some_and(|(_, d)| d.kind == Kind::Interface))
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
        let Some(first) = found.first() else {
            return if external { Err(()) } else { Ok(None) };
        };
        // Another method with as many parameters leaves a doubt.
        if !found.iter().all(|f| f.1 == first.1 || self.overrides(first, f)) {
            return Err(());
        }
        Ok(Some(first.1))
    }

    /// The type of a parameter of a lambda without types, by the method that takes the lambda.
    fn lambda(&self, s: &Source, lambda: Node, index: usize, depth: usize) -> Option<Type> {
        let depth = depth.checked_sub(1)?;
        let list = lambda.parent()?;
        match list.kind() {
            "variable_declarator" => return self.takes(&self.type_at(s, child(list.parent()?, "type")?, depth)?, index, depth),
            "cast_expression" => return self.takes(&self.type_at(s, child(list, "type")?, depth)?, index, depth),
            "argument_list" => {}
            _ => return None,
        }
        let call = list.parent().filter(|c| c.kind() == "method_invocation")?;
        let all = arguments(list);
        let at = all.iter().position(|n| *n == lambda)?;
        let name = s.text(child(call, "name")?);
        if let Some(object) = child(call, "object")
            && let Some(at) = jdk::collects(s.text(object), name, at)
        {
            return if at == index || s.text(object) == b"Comparator" { self.collected(s, list, depth) } else { None };
        }
        let of = self.receiver(s, call, depth)?;
        // Several can take it, when they agree.
        let mut found = None;
        let methods = match of {
            Type { of: Head::Here(id), dims: 0, .. } => self.methods(id, name, Some(all.len())).ok()?.0,
            _ => vec![],
        };
        for (_, id, _) in methods {
            let m = self.source(id.0, id.1)?;
            let node = m.node(id.2)?.parent()?;
            let mut given = self.given_to(&of, id);
            let t = self.type_at(&m, parameter_type(*parameters(node).get(at)?)?, depth)?;
            if t.dims > 0 || matches!(t.of, Head::Here(i) if self.source(i.0, i.1).is_some_and(|s| s.decl(i.2).is_some_and(|d| d.1.kind != Kind::Interface))) {
                continue;
            }
            let last = m.text(parameter_type(parameters(node)[at])?);
            let functional = [&b"Function"[..], b"Operator", b"Predicate", b"Supplier", b"Consumer"].iter().any(|n| last.ends_with(n));
            if t.of == Head::Final || (t.of == Head::Outside && !functional) {
                continue;
            }
            // One that does not take the other arguments is not called.
            let takes = |(p, a): (&Node, &Node)| *a == lambda || parameter_type(*p).is_none_or(|p| self.can_take(s, (&m, p), *a, depth));
            if !parameters(node).iter().zip(&all).all(takes) {
                continue;
            }
            given.extend(self.shown(s, &m, node, &all, false, depth));
            let t = self.takes(&t.fill(&given)?, index, depth)?;
            if found.as_ref().is_some_and(|f| *f != t) {
                return None;
            }
            found = Some(t);
        }
        found.or_else(|| {
            let (of, t) = self.jdk(&of)?;
            of.takes(name, at, all.len(), index).and_then(|i| t.arg(i))
        })
    }

    /// Whether a parameter can take an argument. In doubt it can.
    fn can_take(&self, s: &Source, (m, parameter): (&Source, Node), argument: Node, depth: usize) -> bool {
        let Some(Head::Here(wanted)) = self.type_at(m, parameter, depth).map(|t| t.of) else { return true };
        match self.type_of(s, argument, depth).and_then(|t| self.solid(t, depth)) {
            Some(Type { of: Head::Here(id), dims: 0, .. }) => {
                let (all, sure) = self.all_above(id);
                !sure || all.contains(&wanted)
            }
            _ => true,
        }
    }

    /// The type of what a collector or a comparator gets: `shops.collect(Collectors.toMap(s -> …))`.
    fn collected(&self, s: &Source, list: Node, depth: usize) -> Option<Type> {
        let depth = depth.checked_sub(1)?;
        let inner = list.parent()?;
        let list = inner.parent().filter(|l| l.kind() == "argument_list")?;
        let call = list.parent().filter(|c| c.kind() == "method_invocation")?;
        let (object, name) = (child(call, "object")?, s.text(child(call, "name")?));
        if s.text(object) == b"Collectors" {
            return if matches!(name, b"groupingBy" | b"partitioningBy" | b"filtering") { self.collected(s, list, depth) } else { None };
        }
        let (of, t) = self.jdk(&self.receiver(s, call, depth)?)?;
        (matches!(of, Jdk::Stream | Jdk::Collection) && matches!(name, b"collect" | b"sorted" | b"min" | b"max" | b"sort")).then(|| t.arg(0))?
    }

    /// The type of the JDK that this one is, with what stands in its `<…>`.
    fn jdk(&self, t: &Type) -> Option<(Jdk, Type)> {
        let found = self.seen_as(t, |t| matches!(t.of, Head::Jdk(_))).filter(|_| t.dims == 0)?;
        let Head::Jdk(of) = found.of else { return None };
        Some((of, found))
    }

    /// The type of a parameter of the only abstract method of an interface.
    fn takes(&self, t: &Type, index: usize, depth: usize) -> Option<Type> {
        let id = match t.of {
            Head::Jdk(of) => return of.given(index).and_then(|i| t.arg(i)),
            Head::Here(id) => id,
            _ => return None,
        };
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
        let of = self.type_at(&s, parameter_type(*parameters(s.node(id.2)?.parent()?).get(index)?)?, depth)?;
        of.fill(&self.given_to(t, id))
    }

    /// The type of what a lambda or a reference to a method gives for an argument.
    fn gives(&self, s: &Source, node: Node, depth: usize) -> Option<Type> {
        let depth = depth.checked_sub(1)?;
        match node.kind() {
            "lambda_expression" => {
                let body = child(node, "body")?;
                if body.kind() != "block" {
                    return self.type_of(s, body, depth);
                }
                let (mut all, mut found) = (children(body), None);
                while let Some(n) = all.pop() {
                    match n.kind() {
                        "return_statement" => {
                            if found.replace(*children(n).first()?).is_some() {
                                return None;
                            }
                        }
                        "lambda_expression" | "class_body" => {}
                        _ => all.extend(children(n)),
                    }
                }
                self.type_of(s, found?, depth)
            }
            "method_reference" => {
                let object = node.named_child(0)?;
                let of = match object.kind() {
                    "type_identifier" | "scoped_type_identifier" | "generic_type" | "array_type" => self.type_at(s, object, depth),
                    _ => self.type_of(s, object, depth),
                };
                let mut of = self.solid(of?, depth)?;
                if of.args.is_empty() {
                    of.args.push(None);
                }
                let name = children(node).into_iter().last().filter(|n| *n != object);
                let Some(name) = name else { return s.text(node).ends_with(b"new").then_some(of) };
                let Type { of: Head::Here(id), dims: 0, .. } = of else { return None };
                let (found, external) = self.methods(id, s.text(name), None).ok()?;
                let found = self.not_overridden(&found);
                match &found[..] {
                    [m] if !external => self.member_type(&of, m.1, vec![], depth),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// The class whose method a call without an object means: the innermost one that has a method of this name.
    fn owner(&self, s: &Source, node: Node, name: &[u8], depth: usize) -> Option<Id> {
        for scope in s.scopes(node) {
            let (id, below) = match scope {
                Scope::Named(id) => (id, false),
                Scope::Unnamed(body, of) => {
                    if members_of(body, "method_declaration").into_iter().filter_map(|m| child(m, "name")).any(|n| s.text(n) == name) {
                        return None;
                    }
                    match self.type_at(s, of?, depth)?.of {
                        Head::Here(id) => (id, true),
                        Head::Jdk(_) if !OBJECT.iter().any(|m| m.as_bytes() == name) => continue,
                        _ => return None,
                    }
                }
            };
            if s.decl(id.2).is_some_and(|(_, d)| d.kind == Kind::Enum && s.at == (id.0, id.1)) && ENUM.contains(&name) {
                return None;
            }
            let (all, sure) = self.all_above(id);
            if all.iter().any(|t| self.source(t.0, t.1).is_some_and(|s| s.members(t.2, name).any(|d| d.kind.is_callable() && (*t == id && !below || d.flags & PRIVATE == 0)))) {
                return Some(id);
            }
            if !sure || all.iter().any(|t| self.above(*t, depth).external) {
                return None;
            }
        }
        None
    }

    /// The type whose member an `import static` gives this name. `Err` when it is none of the repository.
    fn imported(&self, s: &Source, name: &[u8]) -> Option<Result<Id, ()>> {
        let text = |i: &crate::symbols::extract::Import| -> String { String::from_utf8_lossy(&s.text[i.path.clone()]).split_whitespace().collect() };
        let named = |path: &str| {
            let of = self.named(path.rsplit('.').next().unwrap_or_default().as_bytes());
            let all: Vec<Id> = of.iter().filter(|d| d.1.is_type() && format!("{}.{}", d.3, d.2.join(".")) == path).map(|d| d.0).collect();
            self.seen_from(s, all)
        };
        let name = str::from_utf8(name).ok()?;
        let mut all = s.parsed.imports.iter().filter(|i| i.is_static && !i.wildcard).map(text);
        if let Some(path) = all.find(|p| p.rsplit_once('.').is_some_and(|p| p.1 == name)) {
            let of = path.rsplit_once('.')?.0;
            return match named(of) {
                Some(id) => Some(Ok(id)),
                None => self.is_foreign(of).then_some(Err(())),
            };
        }
        // With several, another one can have it too.
        let mut all = s.parsed.imports.iter().filter(|i| i.is_static && i.wildcard).map(text);
        let id = named(&all.next().filter(|_| all.next().is_none())?)?;
        let has = |t: &Id| self.source(t.0, t.1).is_some_and(|s| s.members(t.2, name.as_bytes()).next().is_some());
        self.all_above(id).0.iter().any(has).then_some(Ok(id))
    }

    /// Whether what has this full name is surely not of this repository, and so extends nothing of it. What is generated
    /// for the repository has a package that begins as those of the repository do.
    fn is_foreign(&self, path: &str) -> bool {
        let begin = |p: &str| p.split('.').take(2).collect::<Vec<_>>().join(".");
        if ["java.", "javax."].iter().any(|p| path.starts_with(p)) {
            return true;
        }
        let own = self.own.get_or_init(|| {
            let (mut count, mut packages) = (HashMap::<String, usize>::new(), HashSet::new());
            for (p, f) in self.symbols.files() {
                let table = &self.symbols.parts[p].table;
                let file = table.file(f);
                if file.language.is_some_and(|l| matches!(LANGUAGES[l].name, "java" | "kotlin"))
                    && let Some(package) = table.package(&file)
                {
                    let package = String::from_utf8_lossy(package).into_owned();
                    *count.entry(begin(&package)).or_default() += 1;
                    packages.insert(package);
                }
            }
            let all: usize = count.values().sum();
            (count.into_iter().filter(|c| c.1 * 20 >= all).map(|c| c.0).collect(), packages)
        });
        let package: Vec<&str> = path.split('.').take_while(|p| !p.starts_with(|c: char| c.is_ascii_uppercase())).collect();
        path.contains('.') && !own.0.contains(&begin(path)) && !own.1.contains(&package.join("."))
    }

    /// The type of what a method is called on.
    fn receiver(&self, s: &Source, call: Node, depth: usize) -> Option<Type> {
        match child(call, "object") {
            Some(object) => self.solid(self.type_of(s, object, depth)?, depth),
            None => {
                let name = s.text(child(call, "name")?);
                let of = self.owner(s, call, name, depth).map(|id| self.own(id));
                of.or_else(|| self.imported(s, name)?.ok().map(Type::here))
            }
        }
    }

    fn call(&self, s: &Source, node: Node, depth: usize) -> Option<Id> {
        let depth = depth.checked_sub(1)?;
        let arguments = arguments(child(node, "arguments")?).len();
        let Type { of: Head::Here(of), dims: 0, .. } = self.receiver(s, node, depth)? else { return None };
        self.method(of, s.text(child(node, "name")?), arguments).ok()?
    }

    /// The type of what a call gives.
    fn result(&self, s: &Source, node: Node, depth: usize) -> Option<Type> {
        let name = s.text(child(node, "name")?);
        let all = arguments(child(node, "arguments")?);
        if let Some(object) = child(node, "object")
            && s.text(object) == b"Objects"
            && name.starts_with(b"requireNonNull")
        {
            return self.type_of(s, *all.first()?, depth);
        }
        if name == b"toString" && all.is_empty() {
            return Some(Head::Final.into());
        }
        if name == b"getClass" && all.is_empty() {
            return Some(Type { args: vec![None], ..Head::Jdk(Jdk::Class).into() });
        }
        if let Some(object) = child(node, "object")
            && let Some(of) = jdk::makes(s.text(object), name)
        {
            let mut types = all.iter().map(|a| self.type_of(s, *a, depth));
            let first = types.next()??;
            if let jdk::Makes::Elements = of {
                return (first.dims > 0).then(|| Type { args: vec![Some(Type { dims: first.dims - 1, ..first })], ..Head::Jdk(Jdk::Stream).into() });
            }
            if first.dims > 0 {
                return None;
            }
            return match of {
                jdk::Makes::Of(of) => types.all(|t| t.as_ref() == Some(&first)).then(|| Type { args: vec![Some(first)], ..Head::Jdk(of).into() }),
                _ => Some(first),
            };
        }
        // What is not generic gives nothing of this repository, unless an argument says what.
        let plain = || {
            let one = |a: &Node| self.type_of(s, *a, depth).is_some_and(|t| matches!(t.of, Head::Outside | Head::Final) && t.args.is_empty());
            all.iter().all(|a| a.kind() != "class_literal" && (a.kind().ends_with("_literal") || one(a))).then(|| Head::Outside.into())
        };
        let of = match self.receiver(s, node, depth) {
            Some(of) => of,
            // `Base64.getDecoder()`
            None => {
                let object = child(node, "object").filter(|o| o.kind() == "identifier")?;
                let of_type = matches!(self.variable(s, object, depth), Ok(None)) || like_type(s, object);
                return if of_type && self.outside(s, object).is_some() { plain() } else { None };
            }
        };
        if matches!(of.of, Head::Outside | Head::Final) && of.dims == 0 && of.args.is_empty() {
            return plain();
        }
        if let Type { of: Head::Here(id), dims: 0, .. } = of {
            let (found, _) = self.methods(id, name, Some(all.len())).ok()?;
            if let Some(first) = found.first() {
                let t = self.returns(s, &of, first.1, &all, depth)?;
                // Another one with as many parameters gives the same.
                let others = self.not_overridden(&found);
                return others.iter().skip(1).all(|m| self.returns(s, &of, m.1, &all, depth).as_ref() == Some(&t)).then_some(t);
            }
        }
        let (of, t) = self.jdk(&of)?;
        let arg = |i: usize| t.arg(i);
        Some(match of.gives(name, all.len())? {
            jdk::Gives::Arg(i) => arg(i)?,
            jdk::Gives::Same => t,
            jdk::Gives::Of(of, which) => Type { args: which.iter().map(|i| arg(*i)).collect(), ..Head::Jdk(of).into() },
            jdk::Gives::Mapped => Type { args: vec![self.gives(s, *all.first()?, depth)], ..t },
            jdk::Gives::Flat => self.gives(s, *all.first()?, depth)?,
            jdk::Gives::Entries => {
                let entry = Type { args: vec![arg(0), arg(1)], ..Head::Jdk(Jdk::Entry).into() };
                Type { args: vec![Some(entry)], ..Head::Jdk(Jdk::Collection).into() }
            }
            jdk::Gives::Collected => {
                let to = children(*all.first()?);
                let known = s.text(*to.first()?) == b"Collectors" && matches!(s.text(*to.get(1)?), b"toList" | b"toSet" | b"toUnmodifiableList" | b"toUnmodifiableSet");
                known.then(|| Type { args: vec![arg(0)], ..Head::Jdk(Jdk::Collection).into() })?
            }
        })
    }

    /// The type of what a method gives, with the parameters of its own that its arguments show: `get(Shop.class)`.
    fn returns(&self, s: &Source, of: &Type, method: Id, all: &[Node], depth: usize) -> Option<Type> {
        let m = self.source(method.0, method.1)?;
        let more = self.shown(s, &m, m.node(method.2)?.parent()?, all, true, depth);
        self.member_type(of, method, more, depth)
    }

    /// What the parameters of a generic method are, as its arguments show it.
    fn shown(&self, s: &Source, m: &Source, method: Node, all: &[Node], lambdas: bool, depth: usize) -> Given {
        let vars = type_parameters(method);
        if vars.is_empty() {
            return vec![];
        }
        let takes: Vec<(Node, Option<Type>)> = parameters(method).into_iter().filter_map(|p| Some((p, self.type_at(m, parameter_type(p)?, depth)))).collect();
        let one = |v: Id| -> Option<Type> {
            let mut plain: Option<Type> = None;
            for ((p, t), a) in takes.iter().zip(all) {
                let Some(t) = t.as_ref().filter(|t| mentions(t, v)) else { continue };
                let lambda = matches!(a.kind(), "lambda_expression" | "method_reference");
                let found = if lambda {
                    let last = match t.of {
                        Head::Jdk(Jdk::Holder) => 0,
                        Head::Jdk(Jdk::Takes) => 1,
                        _ => usize::MAX,
                    };
                    t.arg(last).filter(|t| lambdas && *t == Head::Var(v).into()).and_then(|_| self.gives(s, *a, depth))
                } else {
                    self.type_of(s, *a, depth).and_then(|a| self.part(t, &a, v))
                };
                // What stands in `<…>` is exactly that type.
                if t.of != Head::Var(v) && !lambda && found.is_some() {
                    return found;
                }
                if p.kind() == "spread_parameter" || found.is_none() || plain.as_ref().is_some_and(|p| Some(p) != found.as_ref()) {
                    return None;
                }
                plain = found;
            }
            plain
        };
        vars.into_iter().map(|v| (m.at.0, m.at.1, v.start_byte())).map(|v| (v, one(v))).collect()
    }

    /// What stands in `a` where `of` has the parameter `v`.
    fn part(&self, of: &Type, a: &Type, v: Id) -> Option<Type> {
        if of.of == Head::Var(v) {
            return (a.dims >= of.dims && a.of != Head::Any).then(|| Type { dims: a.dims - of.dims, ..a.clone() });
        }
        if of.dims != a.dims {
            return None;
        }
        let a = self.seen_as(a, |t| t.of == of.of)?;
        of.args.iter().zip(&a.args).find_map(|(o, a)| self.part(o.as_ref()?, a.as_ref()?, v))
    }

    fn field_of(&self, s: &Source, node: Node, depth: usize) -> Option<(Type, Id)> {
        let depth = depth.checked_sub(1)?;
        let of = self.solid(self.type_of(s, child(node, "object")?, depth)?, depth)?;
        let Type { of: Head::Here(id), dims: 0, .. } = of else { return None };
        Some((of, self.field(id, s.text(child(node, "field")?), depth).ok()??))
    }

    /// The type that the declaration of a field or of a method gives it.
    fn declared(&self, id: Id, depth: usize) -> Option<Type> {
        let s = self.source(id.0, id.1)?;
        let (_, d) = s.decl(id.2)?;
        let node = s.node(d.name.start)?.parent()?;
        if node.kind() == "enum_constant" {
            return s.parsed.decls.get(d.parent as usize).map(|d| Type::here(s.id(d)));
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
                let of = if parent.kind() == "object_creation_expression" {
                    for f in members_of(n, "field_declaration") {
                        let named = children(f).into_iter().filter(|d| d.kind() == "variable_declarator").find(|d| child(*d, "name").is_some_and(|n| s.text(n) == name));
                        if let Some(d) = named {
                            let of = child(f, "type").filter(|_| child(d, "dimensions").is_none());
                            return of.and_then(|t| self.type_at(s, t, depth)).ok_or(()).map(Some);
                        }
                    }
                    child(parent, "type").and_then(|t| self.type_at(s, t, depth)).ok_or(())?
                } else {
                    let id = child(parent, "name").filter(|_| parent.kind() != "enum_constant").and_then(|n| s.decl(n.start_byte())).map(|(_, d)| s.id(d));
                    self.own(id.ok_or(())?)
                };
                let id = match of.of {
                    Head::Here(id) => id,
                    Head::Jdk(_) => {
                        n = parent;
                        continue;
                    }
                    _ => return Err(()),
                };
                let field = if parent.kind() == "object_creation_expression" { self.field_given(id, name, depth) } else { self.field(id, name, depth) };
                match field {
                    Ok(Some(f)) => return self.member_type(&of, f, vec![], depth).ok_or(()).map(Some),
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
        if s.text(given) == b"var" && of.kind() == "enhanced_for_statement" {
            let all = child(of, "value").and_then(|v| self.type_of(s, v, depth)).and_then(|t| self.solid(t, depth)).ok_or(())?;
            if all.dims > 0 {
                return Ok(Some(Type { dims: all.dims - 1, ..all }));
            }
            return self.jdk(&all).filter(|(of, _)| *of == Jdk::Collection).and_then(|(_, t)| t.arg(0)).ok_or(()).map(Some);
        }
        let found = if s.text(given) == b"var" { value.and_then(|v| self.type_of(s, v, depth)) } else { self.type_at(s, given, depth) };
        found.ok_or(()).map(Some)
    }

    fn type_of(&self, s: &Source, node: Node, depth: usize) -> Option<Type> {
        let depth = depth.checked_sub(1)?;
        // `Shop.open()`
        let named = || self.type_named(s, node, depth).map(Type::here);
        match node.kind() {
            "identifier" => match self.variable(s, node, depth) {
                Ok(Some(t)) => Some(t),
                _ if let Some(Ok(id)) = self.imported(s, s.text(node)) => {
                    let f = self.field(id, s.text(node), depth).ok()??;
                    self.member_type(&Type::here(id), f, vec![], depth)
                }
                Ok(None) => named(),
                Err(()) if like_type(s, node) => named(),
                Err(()) => None,
            },
            "this" => match s.scopes(node).into_iter().next()? {
                Scope::Named(id) => Some(self.own(id)),
                Scope::Unnamed(..) => None,
            },
            "super" => match s.scopes(node).into_iter().next()? {
                Scope::Named(id) => {
                    let of = Head::Here(self.above(id, depth).class?);
                    Some(self.seen_as(&self.own(id), |t| t.of == of).unwrap_or(of.into()))
                }
                Scope::Unnamed(..) => None,
            },
            "parenthesized_expression" => self.type_of(s, *children(node).last()?, depth),
            "method_invocation" => self.result(s, node, depth),
            "field_access" => match self.field_of(s, node, depth) {
                Some((of, f)) => self.member_type(&of, f, vec![], depth),
                None => named(),
            },
            "cast_expression" | "object_creation_expression" => self.type_at(s, child(node, "type")?, depth),
            "class_literal" => {
                let of = *children(node).first()?;
                Some(Type { args: vec![self.type_at(s, of, depth)], ..Head::Jdk(Jdk::Class).into() })
            }
            "string_literal" => Some(Head::Final.into()),
            "array_access" => self.type_of(s, child(node, "array")?, depth).filter(|t| t.dims > 0).map(|t| Type { dims: t.dims - 1, ..t }),
            "ternary_expression" => {
                let of = |name| self.type_of(s, child(node, name)?, depth);
                of("consequence").filter(|t| of("alternative").as_ref() == Some(t))
            }
            _ => None,
        }
    }
}
