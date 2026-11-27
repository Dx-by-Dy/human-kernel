//! D5–D7 and the wiring list: what the functions of the shell do with kernel objects
//! (D64).
//!
//! - D5. The shell does not choose a kernel object. An `if` or `match` is an error when
//!   the value of one of its branches is a kernel object built right there (a variant,
//!   a struct literal, a constructor or decoder of a kernel type), or when more than
//!   one of its branches builds one. A branch that wraps the object (`Some(..)`,
//!   `Ok(Reply::to(..))`) next to branches that build nothing is technical and passes.
//!   So do the combinators `then`, `then_some`, `unwrap_or`, `unwrap_or_else`,
//!   `map_or` and `map_or_else`, except when a kernel object is built in their
//!   arguments.
//! - D6. The shell does not serialize kernel objects: a call of a serializing function
//!   of a format crate (`serde_json::to_value`, `postcard::to_vec`) on a kernel type,
//!   or on a value whose type the check cannot see, and `to_string`, `to_vec`,
//!   `serialize` on a value of a kernel type. Contracts, parts of command data with
//!   public fields, identifiers and kinds of entities may be serialized; command data
//!   itself is a witness (`Payload: Witness`) and may not.
//! - D7. The shell does not branch on a field of a contract: a field of a value whose
//!   type is a contract in the condition of an `if` or `while`, the scrutinee or a
//!   guard of a `match`, or `matches!`.
//!
//! Without types, the check follows the types of local names itself: parameters, `let`
//! with a type or with a value it can see through (a struct literal, a constructor of a
//! kernel type, a function of the kernel or the shell with a declared return type, a
//! field), patterns `Some(x)`, `Ok(x)`, `Json(x)` and `for` loops. Test code is skipped.

use std::collections::{BTreeSet, HashMap, HashSet};

use syn::visit::Visit;
use syn::{Block, Expr, Item, ItemStruct, Member, Pat, Stmt, Type};

use super::Sink;
use super::shell::{FORMATS, Kernels};
use crate::kernel::Kind;
use crate::names::Scope;
use crate::report::Wire;
use crate::source::Crate;
use crate::syntax::{compact, last_ident, peel_expr, place_of};

/// Functions of format crates that serialize.
const SERIALIZING: [&str; 13] = [
    "to_value",
    "to_string",
    "to_string_pretty",
    "to_vec",
    "to_vec_pretty",
    "to_writer",
    "to_writer_pretty",
    "to_allocvec",
    "to_stdvec",
    "to_bytes",
    "to_slice",
    "to_extend",
    "to_io",
];
/// Methods that turn a value into primitives.
const FLATTENING: [&str; 3] = ["to_string", "to_vec", "serialize"];
/// Combinators that choose between a value and another one.
const CHOOSING: [&str; 6] = ["then", "then_some", "unwrap_or", "unwrap_or_else", "map_or", "map_or_else"];
/// Methods whose result has the type of their receiver.
const SAME: [&str; 6] = ["clone", "to_owned", "as_ref", "borrow", "as_mut", "by_ref"];
/// Methods whose result is what their receiver wraps.
const UNWRAP: [&str; 4] = ["unwrap", "expect", "unwrap_or_default", "into_inner"];
/// Types that hold one value of their first generic argument.
const HOLDERS: [&str; 10] = ["Option", "Result", "Vec", "VecDeque", "HashSet", "BTreeSet", "Box", "Rc", "Arc", "Json"];
/// Types that stand for their first generic argument.
const POINTERS: [&str; 4] = ["Box", "Rc", "Arc", "Cow"];

const CHOICE_HELP: &str = "the shell does not choose a kernel object: build each event once from decoded values (`let v = decode(x)?;`, `let Some(v) = .. else { return .. };`); if the event depends on what came from outside, pass the raw outcome to a kernel decoder and let a branch of a decision choose";
const SERIALIZE_HELP: &str = "a kernel object leaves the kernel through a contract or command data: send a contract as it is (`Json(view)`), read command data through its public methods; serializing a kernel object lets the shell read what the kernel hides";
const UNSEEN_HELP: &str =
    "name the type of what is serialized (`let body: Body = ..`), so the check can see it is not a kernel type";
const CONTRACT_HELP: &str = "the shell does not branch on a contract: it goes to the client as it is, and an action goes through an event that a decision of the kernel accepts or rejects; if the shell needs a value, the kernel computes it";

/// Where a type is written: names in it are resolved there.
#[derive(Clone, Copy, PartialEq, Eq)]
enum At {
    /// A module of the shell.
    Shell(usize),
    /// A kernel in the list and its module.
    Kernel(usize, usize),
}

#[derive(Clone)]
struct Typed {
    at: At,
    ty: Type,
}

/// What a type path names.
enum Named<'a> {
    Kernel(usize, usize),
    Struct(usize, &'a ItemStruct),
    Other,
}

/// A kernel object built by an expression.
struct Built {
    /// `OrderEvent::Place`, `Amount`.
    text: String,
    /// The machine, for an event.
    machine: Option<String>,
}

pub fn check(krate: &Crate, kernels: &Kernels, sink: &mut Sink) {
    let scopes: Vec<Scope> = krate.modules.iter().map(Scope::of).collect();
    let mut structs = HashMap::new();
    let mut functions = HashMap::new();
    for (module, m) in krate.modules.iter().enumerate().filter(|(_, m)| !m.test) {
        for item in &m.items {
            let mut path = m.path.clone();
            match item {
                Item::Struct(s) => {
                    path.push(s.ident.to_string());
                    structs.insert(path, (module, s));
                }
                Item::Fn(f) => {
                    path.push(f.sig.ident.to_string());
                    functions.insert(path, (module, &f.sig));
                }
                _ => {}
            }
        }
    }
    let types = Types { kernels, scopes: &scopes, structs, functions };
    for (module, m) in krate.modules.iter().enumerate().filter(|(_, m)| !m.test) {
        let file = sink.file_of(module);
        let mut flow = Flow {
            types: &types,
            module,
            file: file.clone(),
            env: HashMap::new(),
            chained: HashSet::new(),
            found: Vec::new(),
            wires: Vec::new(),
            current: Vec::new(),
        };
        for item in &m.items {
            flow.visit_item(item);
        }
        for (check, place, message, help) in flow.found {
            sink.push(check, &file, place, message, help);
        }
        for wire in flow.wires {
            sink.wire(wire);
        }
    }
}

/// Names and types of the shell and the kernels, for following local names.
struct Types<'a> {
    kernels: &'a Kernels<'a>,
    scopes: &'a [Scope],
    structs: HashMap<Vec<String>, (usize, &'a ItemStruct)>,
    functions: HashMap<Vec<String>, (usize, &'a syn::Signature)>,
}

impl<'a> Types<'a> {
    fn named(&self, at: At, path: &syn::Path) -> Named<'a> {
        match at {
            At::Shell(module) => {
                let full = self.scopes[module].resolve_path(path);
                if let Some((kernel, ty)) = self.kernels.type_in(&full) {
                    return Named::Kernel(kernel, ty);
                }
                match self.structs.get(&full) {
                    Some(&(module, item)) => Named::Struct(module, item),
                    None => Named::Other,
                }
            }
            At::Kernel(kernel, module) => match self.kernels.list[kernel].1.lookup(module, path) {
                Some(ty) => Named::Kernel(kernel, ty),
                None => Named::Other,
            },
        }
    }

    fn kernel_name(&self, kernel: usize, ty: usize) -> &str {
        &self.kernels.list[kernel].1.types[ty].name
    }

    fn has(&self, kernel: usize, ty: usize, kind: Kind) -> bool {
        self.kernels.list[kernel].1.has(ty, kind)
    }

    /// What the shell may serialize: contracts and parts of command data that are not
    /// domain types, identifiers and kinds of entities.
    fn may_serialize(&self, kernel: usize, ty: usize) -> bool {
        let has = |kind| self.has(kernel, ty, kind);
        has(Kind::Identity)
            || has(Kind::EntityKind)
            || ((has(Kind::Contract) || has(Kind::Payload)) && !has(Kind::Value) && !has(Kind::Witness))
    }

    /// The first kernel type inside `typed` the shell may not serialize, looking into
    /// the fields of structs of the shell.
    fn forbidden(&self, typed: &Typed, depth: usize) -> Option<String> {
        for path in crate::syntax::type_paths(&typed.ty) {
            match self.named(typed.at, path) {
                Named::Kernel(kernel, ty) if !self.may_serialize(kernel, ty) => {
                    return Some(self.kernel_name(kernel, ty).to_string());
                }
                Named::Struct(module, item) if depth < 4 => {
                    for field in &item.fields {
                        let inner = Typed { at: At::Shell(module), ty: field.ty.clone() };
                        if let Some(found) = self.forbidden(&inner, depth + 1) {
                            return Some(found);
                        }
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// The struct or kernel type a value of `typed` is, through references and `Box`.
    fn struct_of(&self, typed: &Typed) -> Named<'a> {
        let mut ty = &typed.ty;
        loop {
            ty = match ty {
                Type::Reference(r) => &r.elem,
                Type::Paren(p) => &p.elem,
                Type::Group(g) => &g.elem,
                Type::Path(p) => {
                    let Some(last) = p.path.segments.last() else { return Named::Other };
                    if POINTERS.contains(&last.ident.to_string().as_str())
                        && let Some(inner) = first_argument(last)
                    {
                        inner
                    } else {
                        return self.named(typed.at, &p.path);
                    }
                }
                _ => return Named::Other,
            };
        }
    }

    /// What `typed` holds: `T` of `Option<T>`, `Vec<T>`, `&[T]`, `Json<T>`.
    fn inner(&self, typed: &Typed) -> Option<Typed> {
        let mut ty = &typed.ty;
        loop {
            ty = match ty {
                Type::Reference(r) => &r.elem,
                Type::Paren(p) => &p.elem,
                Type::Group(g) => &g.elem,
                Type::Slice(s) => return Some(Typed { at: typed.at, ty: (*s.elem).clone() }),
                Type::Array(a) => return Some(Typed { at: typed.at, ty: (*a.elem).clone() }),
                Type::Path(p) => {
                    let last = p.path.segments.last()?;
                    if !HOLDERS.contains(&last.ident.to_string().as_str()) {
                        return None;
                    }
                    return first_argument(last).map(|inner| Typed { at: typed.at, ty: inner.clone() });
                }
                _ => return None,
            };
        }
    }

    fn field(&self, typed: &Typed, member: &Member) -> Option<Typed> {
        let is_member = |field: &syn::Field, position: usize| match member {
            Member::Named(name) => field.ident.as_ref() == Some(name),
            Member::Unnamed(index) => usize::try_from(index.index).is_ok_and(|i| i == position),
        };
        match self.struct_of(typed) {
            Named::Kernel(kernel, ty) => {
                let def = &self.kernels.list[kernel].1.types[ty];
                let Item::Struct(item) = &def.item else { return None };
                let (_, field) = item.fields.iter().enumerate().find(|(i, f)| is_member(f, *i))?;
                Some(Typed { at: At::Kernel(kernel, def.module), ty: field.ty.clone() })
            }
            Named::Struct(module, item) => {
                let (_, field) = item.fields.iter().enumerate().find(|(i, f)| is_member(f, *i))?;
                Some(Typed { at: At::Shell(module), ty: field.ty.clone() })
            }
            Named::Other => None,
        }
    }

    /// The kernel object `expr` builds itself, not inside its parts.
    fn built(&self, module: usize, expr: &Expr) -> Option<Built> {
        let scope = &self.scopes[module];
        match peel_expr(expr) {
            Expr::Path(p) if p.qself.is_none() => self.object_at(scope, &p.path, false),
            Expr::Struct(s) if s.qself.is_none() => self.object_at(scope, &s.path, false),
            Expr::Call(call) => match peel_expr(&call.func) {
                Expr::Path(p) if p.qself.is_none() => self.object_at(scope, &p.path, true),
                _ => None,
            },
            _ => None,
        }
    }

    fn object_at(&self, scope: &Scope, path: &syn::Path, called: bool) -> Option<Built> {
        let full = scope.resolve_path(path);
        if !self.kernels.is_kernel_path(&full) || full.len() < 2 {
            return None;
        }
        let (owner, last) = full.split_at(full.len() - 1);
        let last = last.first()?;
        let object = |kernel: usize, ty: usize| {
            let has = |kind| self.has(kernel, ty, kind);
            !(has(Kind::Identity) || has(Kind::EntityKind) || has(Kind::Contract))
        };
        let machine_of = |kernel: usize, ty: usize| {
            let index = self.kernels.list[kernel].1;
            index.events.get(&ty).map(|&machine| index.types[machine].name.clone())
        };
        if let Some((kernel, ty)) = self.kernels.type_in(owner) {
            let def = &self.kernels.list[kernel].1.types[ty];
            if let Item::Enum(e) = &def.item
                && e.variants.iter().any(|v| v.ident == last)
            {
                return object(kernel, ty)
                    .then(|| Built { text: format!("{}::{last}", def.name), machine: machine_of(kernel, ty) });
            }
            let constructor = called
                && (*last == "try_from"
                    || *last == "from"
                    || self.kernels.list[kernel].1.constructors(ty).iter().any(|c| c.sig.ident == last));
            if constructor {
                return object(kernel, ty).then(|| Built { text: def.name.clone(), machine: None });
            }
        }
        if last.starts_with(char::is_uppercase)
            && let Some((kernel, ty)) = self.kernels.type_in(&full)
            && self.kernels.list[kernel].1.types[ty].name == *last
            && matches!(self.kernels.list[kernel].1.types[ty].item, Item::Struct(_))
        {
            return object(kernel, ty).then(|| Built { text: last.clone(), machine: machine_of(kernel, ty) });
        }
        None
    }

    /// Every kernel object built anywhere inside what `visit` visits.
    fn builds_in<'s>(&'s self, module: usize, visit: impl FnOnce(&mut Builds<'s, 'a>)) -> Vec<String> {
        let mut builds = Builds { types: self, module, found: Vec::new() };
        visit(&mut builds);
        builds.found
    }
}

fn first_argument(segment: &syn::PathSegment) -> Option<&Type> {
    let syn::PathArguments::AngleBracketed(args) = &segment.arguments else { return None };
    args.args.iter().find_map(|arg| match arg {
        syn::GenericArgument::Type(ty) => Some(ty),
        _ => None,
    })
}

struct Builds<'t, 'a> {
    types: &'t Types<'a>,
    module: usize,
    found: Vec<String>,
}

impl<'ast> Visit<'ast> for Builds<'_, '_> {
    fn visit_expr(&mut self, expr: &'ast Expr) {
        if let Some(built) = self.types.built(self.module, expr) {
            if !self.found.contains(&built.text) {
                self.found.push(built.text);
            }
            // `Event::Join(Email::decode(x))` is one object for the choice; look inside
            // the arguments only for another call.
            if let Expr::Call(call) = peel_expr(expr) {
                for arg in &call.args {
                    self.visit_expr(arg);
                }
            }
            return;
        }
        syn::visit::visit_expr(self, expr);
    }

    fn visit_item(&mut self, _: &'ast Item) {}
}

/// One branch of an `if` or a `match`.
enum Branch<'a> {
    Block(&'a Block),
    Expr(&'a Expr),
}

impl<'b> Branch<'b> {
    /// The expression that gives the branch its value.
    fn tail(&self) -> Option<&'b Expr> {
        match self {
            Branch::Block(block) => block_tail(block),
            Branch::Expr(expr) => match peel_expr(expr) {
                Expr::Block(inner) => block_tail(&inner.block),
                other => Some(other),
            },
        }
    }

    fn visit(&self, visitor: &mut impl Visit<'b>) {
        match self {
            Branch::Block(block) => visitor.visit_block(block),
            Branch::Expr(expr) => visitor.visit_expr(expr),
        }
    }
}

type Found = (&'static str, (usize, usize), String, &'static str);

struct Flow<'t, 'a> {
    types: &'t Types<'a>,
    module: usize,
    file: std::path::PathBuf,
    env: HashMap<String, Typed>,
    /// `if` expressions that are the `else` of another one: judged with it.
    chained: HashSet<(usize, usize)>,
    found: Vec<Found>,
    wires: Vec<Wire>,
    /// The functions and executors being visited, innermost last.
    current: Vec<Wire>,
}

impl Flow<'_, '_> {
    fn here(&self) -> At {
        At::Shell(self.module)
    }

    fn unit(&self) -> Typed {
        Typed { at: self.here(), ty: syn::parse_quote!(()) }
    }

    /// The type of a value, when the check can see it.
    fn infer(&self, expr: &Expr) -> Option<Typed> {
        match peel_expr(expr) {
            Expr::Path(p) => p.path.get_ident().and_then(|name| self.env.get(&name.to_string()).cloned()),
            Expr::Reference(r) => self.infer(&r.expr),
            Expr::Unary(u) if matches!(u.op, syn::UnOp::Deref(_)) => self.infer(&u.expr),
            Expr::Await(a) => self.infer(&a.base),
            Expr::Try(t) => {
                let typed = self.infer(&t.expr)?;
                Some(self.unwrapped(typed))
            }
            Expr::Struct(s) => Some(Typed { at: self.here(), ty: path_type(&s.path) }),
            Expr::Field(f) => self.types.field(&self.infer(&f.base)?, &f.member),
            Expr::MethodCall(call) => {
                let method = call.method.to_string();
                if SAME.contains(&method.as_str()) {
                    return self.infer(&call.receiver);
                }
                let receiver = self.infer(&call.receiver)?;
                if UNWRAP.contains(&method.as_str()) {
                    return Some(self.unwrapped(receiver));
                }
                // A method of a kernel type: the getters of command data.
                if let Named::Kernel(kernel, ty) = self.types.struct_of(&receiver) {
                    let index = self.types.kernels.list[kernel].1;
                    let found = index.inherent().filter(|b| b.self_type == Some(ty)).find_map(|block| {
                        crate::kernel::methods(&block.item)
                            .find(|m| m.sig.ident == method && crate::syntax::has_receiver(&m.sig))
                            .and_then(|m| crate::syntax::return_type(&m.sig))
                            .map(|ret| Typed { at: At::Kernel(kernel, block.module), ty: ret.clone() })
                    });
                    if found.is_some() {
                        return found;
                    }
                }
                // `delivery.payload()` of a `Delivery<P>` of the driver.
                if method == "payload"
                    && let Type::Path(p) = strip_references(&receiver.ty)
                    && let Some(last) = p.path.segments.last()
                    && last.ident == "Delivery"
                {
                    return first_argument(last).map(|inner| Typed { at: receiver.at, ty: inner.clone() });
                }
                None
            }
            Expr::Call(call) => {
                let Expr::Path(p) = peel_expr(&call.func) else { return None };
                let full = self.types.scopes[self.module].resolve_path(&p.path);
                if self.types.built(self.module, expr).is_some()
                    && let Some((kernel, ty)) = self.types.kernels.type_in(&full[..full.len().saturating_sub(1)])
                {
                    let def = &self.types.kernels.list[kernel].1.types[ty];
                    let ty_path: Type = syn::parse_str(&def.name).ok()?;
                    return Some(Typed { at: At::Kernel(kernel, def.module), ty: ty_path });
                }
                if let Some((kernel, module, sig)) = self.types.kernels.function_at(&full) {
                    return crate::syntax::return_type(sig)
                        .map(|ty| Typed { at: At::Kernel(kernel, module), ty: ty.clone() });
                }
                if let Some(&(module, sig)) = self.types.functions.get(&full) {
                    return crate::syntax::return_type(sig).map(|ty| Typed { at: At::Shell(module), ty: ty.clone() });
                }
                None
            }
            Expr::Lit(_) | Expr::Macro(_) => Some(self.unit()),
            _ => None,
        }
    }

    /// `T` of `Result<T, E>` and `Option<T>`; anything else stays as it is, because a
    /// constructor is already followed to the type it builds.
    fn unwrapped(&self, typed: Typed) -> Typed {
        if let Type::Path(p) = strip_references(&typed.ty)
            && let Some(last) = p.path.segments.last()
            && (last.ident == "Result" || last.ident == "Option")
            && let Some(inner) = first_argument(last)
        {
            return Typed { at: typed.at, ty: inner.clone() };
        }
        typed
    }

    fn bind(&mut self, pat: &Pat, typed: Option<Typed>) {
        match pat {
            Pat::Ident(ident) => {
                let name = ident.ident.to_string();
                match typed {
                    Some(typed) => _ = self.env.insert(name, typed),
                    None => _ = self.env.remove(&name),
                }
                if let Some((_, sub)) = &ident.subpat {
                    self.bind(sub, None);
                }
            }
            Pat::Type(t) => self.bind(&t.pat, Some(Typed { at: self.here(), ty: (*t.ty).clone() })),
            Pat::Reference(r) => self.bind(&r.pat, typed),
            Pat::Paren(p) => self.bind(&p.pat, typed),
            Pat::Guard(g) => self.bind(&g.pat, typed),
            Pat::Or(or) => {
                for case in &or.cases {
                    self.bind(case, typed.clone());
                }
            }
            Pat::TupleStruct(ts) if ts.elems.len() == 1 => {
                let name = last_ident(&ts.path).unwrap_or_default();
                let holder = typed.as_ref().and_then(|t| match strip_references(&t.ty) {
                    Type::Path(p) => last_ident(&p.path),
                    _ => None,
                });
                let fits = match name.as_str() {
                    "Some" => holder.as_deref() == Some("Option"),
                    "Ok" => holder.as_deref() == Some("Result"),
                    _ => holder.as_deref() == Some(name.as_str()),
                };
                let inner = typed.filter(|_| fits).and_then(|t| self.types.inner(&t));
                if let Some(elem) = ts.elems.first() {
                    self.bind(elem, inner);
                }
            }
            other => {
                let mut names = Names(Vec::new());
                names.visit_pat(other);
                for name in names.0 {
                    self.env.remove(&name);
                }
            }
        }
    }

    fn push(&mut self, check: &'static str, place: (usize, usize), message: String, help: &'static str) {
        self.found.push((check, place, message, help));
    }

    /// D5 on an `if` chain or a `match`.
    fn choice(&mut self, keyword: &str, place: (usize, usize), branches: &[Branch]) {
        let direct = branches.iter().find_map(|b| b.tail().and_then(|tail| self.types.built(self.module, tail)));
        if let Some(built) = direct {
            self.push(
                "D5",
                place,
                format!("a branch of this `{keyword}` has the kernel object `{}` as its value", built.text),
                CHOICE_HELP,
            );
            return;
        }
        let mut building = 0;
        let mut all = Vec::new();
        for branch in branches {
            let found = self.types.builds_in(self.module, |builds| branch.visit(builds));
            if !found.is_empty() {
                building += 1;
            }
            for text in found {
                if !all.contains(&text) {
                    all.push(text);
                }
            }
        }
        if building >= 2 {
            let listed = all.iter().map(|t| format!("`{t}`")).collect::<Vec<_>>().join(", ");
            self.push(
                "D5",
                place,
                format!("more than one branch of this `{keyword}` builds a kernel object: {listed}"),
                CHOICE_HELP,
            );
        }
    }

    /// D7 on a condition: fields of contracts read in it.
    fn condition(&mut self, expr: &Expr) {
        let mut fields = FieldReads(Vec::new());
        fields.visit_expr(expr);
        for field in fields.0 {
            let Some(base) = self.infer(&field.base) else { continue };
            let Named::Kernel(kernel, ty) = self.types.struct_of(&base) else { continue };
            if !self.types.has(kernel, ty, Kind::Contract) {
                continue;
            }
            let name = match &field.member {
                Member::Named(name) => name.to_string(),
                Member::Unnamed(index) => index.index.to_string(),
            };
            let contract = self.types.kernel_name(kernel, ty).to_string();
            self.push(
                "D7",
                place_of(&field.member),
                format!("the shell branches on `{name}`, a field of the contract `{contract}`"),
                CONTRACT_HELP,
            );
        }
    }

    /// D6 on what a serializing call or method gets.
    fn serialized(&mut self, expr: &Expr, place: (usize, usize), strict: bool) {
        match self.infer(expr) {
            Some(typed) => {
                if let Some(name) = self.types.forbidden(&typed, 0) {
                    self.push("D6", place, format!("the shell serializes the kernel type `{name}`"), SERIALIZE_HELP);
                }
            }
            None if strict => self.push(
                "D6",
                place,
                "a serializing call on a value whose type the check cannot see".into(),
                UNSEEN_HELP,
            ),
            None => {}
        }
    }

    fn wire_event(&mut self, built: Built) {
        let Some(machine) = built.machine else { return };
        let Some(wire) = self.current.last_mut() else { return };
        let text = format!("{} -> {machine}", built.text);
        if !wire.events.contains(&text) {
            wire.events.push(text);
        }
    }

    fn wire_send(&mut self, machine: String) {
        let Some(wire) = self.current.last_mut() else { return };
        if !wire.sends.contains(&machine) {
            wire.sends.push(machine);
        }
    }

    /// The kernel type a turbofish names, or the type as written.
    fn type_name(&self, ty: &Type) -> String {
        match ty {
            Type::Path(p) => match self.types.named(self.here(), &p.path) {
                Named::Kernel(kernel, found) => self.types.kernel_name(kernel, found).to_string(),
                _ => compact(ty),
            },
            _ => compact(ty),
        }
    }

    fn function(&mut self, name: &syn::Ident, sig: &syn::Signature, body: &Block) {
        let saved = std::mem::take(&mut self.env);
        for input in &sig.inputs {
            if let syn::FnArg::Typed(typed) = input {
                self.bind(&typed.pat, Some(Typed { at: self.here(), ty: (*typed.ty).clone() }));
            }
        }
        self.open(place_of(name).0, format!("fn {name}"));
        self.visit_block(body);
        self.close();
        self.env = saved;
    }

    fn open(&mut self, line: usize, what: String) {
        self.current.push(Wire {
            file: self.file.clone(),
            line,
            what,
            events: Vec::new(),
            sends: Vec::new(),
            runs: None,
        });
    }

    fn close(&mut self) {
        if let Some(wire) = self.current.pop()
            && (!wire.events.is_empty()
                || !wire.sends.is_empty()
                || wire.what.starts_with("machine")
                || wire.what.starts_with("executor"))
        {
            self.wires.push(wire);
        }
    }

    /// `builder.executor::<P>("name", run)`, `.machine::<M>("name")`, `.named::<M>("name")`.
    fn registration(&mut self, call: &syn::ExprMethodCall) -> bool {
        let method = call.method.to_string();
        let Some(Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(name), .. })) = call.args.first().map(peel_expr) else {
            return false;
        };
        let turbofish = call.turbofish.as_ref().and_then(|t| {
            t.args.iter().find_map(|arg| match arg {
                syn::GenericArgument::Type(ty) => Some(ty.clone()),
                _ => None,
            })
        });
        match method.as_str() {
            "machine" | "named" if call.args.len() == 1 => {
                let Some(ty) = turbofish else { return false };
                let what = format!("machine {} as {:?}", self.type_name(&ty), name.value());
                self.open(place_of(&call.method).0, what);
                self.close();
                false
            }
            "executor" if call.args.len() == 2 => {
                let run = peel_expr(&call.args[1]);
                let payload = turbofish.or_else(|| match run {
                    Expr::Closure(closure) => closure.inputs.first().and_then(|input| match input {
                        Pat::Type(t) => match strip_references(&t.ty) {
                            Type::Path(p) => p.path.segments.last().and_then(first_argument).cloned(),
                            _ => None,
                        },
                        _ => None,
                    }),
                    _ => None,
                });
                let payload = payload.map(|ty| self.type_name(&ty)).unwrap_or_else(|| "?".into());
                self.visit_expr(&call.receiver);
                self.open(place_of(&call.method).0, format!("executor {:?} for {payload}", name.value()));
                // `ship` or `|delivery| ship(.., delivery)`: the function that does the work.
                let runs = match run {
                    Expr::Path(p) => Some(&p.path),
                    Expr::Closure(closure) => match peel_expr(&closure.body) {
                        Expr::Call(call) => match peel_expr(&call.func) {
                            Expr::Path(p) => Some(&p.path),
                            _ => None,
                        },
                        _ => None,
                    },
                    _ => None,
                };
                if let Some(wire) = self.current.last_mut() {
                    wire.runs = runs.map(|path| format!("fn {}", compact(path)));
                }
                if !matches!(run, Expr::Path(_)) {
                    self.visit_expr(run);
                }
                self.close();
                true
            }
            _ => false,
        }
    }
}

/// Every identifier in a token stream, inside groups too.
fn idents(tokens: proc_macro2::TokenStream) -> Vec<proc_macro2::Ident> {
    let mut found = Vec::new();
    for token in tokens {
        match token {
            proc_macro2::TokenTree::Ident(ident) => found.push(ident),
            proc_macro2::TokenTree::Group(group) => found.extend(idents(group.stream())),
            _ => {}
        }
    }
    found
}

fn block_tail(block: &Block) -> Option<&Expr> {
    match block.stmts.last() {
        Some(Stmt::Expr(expr, None)) => match peel_expr(expr) {
            Expr::Block(inner) => block_tail(&inner.block),
            other => Some(other),
        },
        _ => None,
    }
}

fn path_type(path: &syn::Path) -> Type {
    Type::Path(syn::TypePath { attrs: Vec::new(), qself: None, path: path.clone() })
}

fn strip_references(mut ty: &Type) -> &Type {
    loop {
        ty = match ty {
            Type::Reference(r) => &r.elem,
            Type::Paren(p) => &p.elem,
            Type::Group(g) => &g.elem,
            _ => return ty,
        };
    }
}

/// Names a pattern binds.
struct Names(Vec<String>);

impl<'ast> Visit<'ast> for Names {
    fn visit_pat_ident(&mut self, ident: &'ast syn::PatIdent) {
        self.0.push(ident.ident.to_string());
        syn::visit::visit_pat_ident(self, ident);
    }
}

/// Field reads in a condition.
struct FieldReads<'ast>(Vec<&'ast syn::ExprField>);

impl<'ast> Visit<'ast> for FieldReads<'ast> {
    fn visit_expr_field(&mut self, field: &'ast syn::ExprField) {
        self.0.push(field);
        syn::visit::visit_expr_field(self, field);
    }
}

impl<'ast> Visit<'ast> for Flow<'_, '_> {
    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        self.function(&item.sig.ident, &item.sig, &item.block);
    }

    fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
        self.function(&item.sig.ident, &item.sig, &item.block);
    }

    fn visit_item_struct(&mut self, _: &'ast ItemStruct) {}

    fn visit_local(&mut self, local: &'ast syn::Local) {
        let mut typed = None;
        if let Some(init) = &local.init {
            self.visit_expr(&init.expr);
            if let Some((_, diverge)) = &init.diverge {
                self.visit_expr(diverge);
            }
            typed = self.infer(&init.expr);
        }
        self.bind(&local.pat, typed);
    }

    fn visit_expr(&mut self, expr: &'ast Expr) {
        if let Some(built) = self.types.built(self.module, expr) {
            self.wire_event(built);
        }
        syn::visit::visit_expr(self, expr);
    }

    fn visit_block(&mut self, block: &'ast Block) {
        let saved = self.env.clone();
        syn::visit::visit_block(self, block);
        self.env = saved;
    }

    fn visit_expr_closure(&mut self, closure: &'ast syn::ExprClosure) {
        let saved = self.env.clone();
        for input in &closure.inputs {
            self.bind(input, None);
        }
        self.visit_expr(&closure.body);
        self.env = saved;
    }

    fn visit_expr_for_loop(&mut self, looped: &'ast syn::ExprForLoop) {
        self.visit_expr(&looped.expr);
        let saved = self.env.clone();
        let element = self.infer(&looped.expr).and_then(|t| self.types.inner(&t));
        self.bind(&looped.pat, element);
        self.visit_block(&looped.body);
        self.env = saved;
    }

    fn visit_expr_while(&mut self, looped: &'ast syn::ExprWhile) {
        self.condition(&looped.cond);
        syn::visit::visit_expr_while(self, looped);
    }

    fn visit_expr_if(&mut self, expr: &'ast syn::ExprIf) {
        let place = place_of(&expr.if_token);
        if !self.chained.contains(&place) {
            let mut branches = vec![Branch::Block(&expr.then_branch)];
            let mut next = expr.else_branch.as_ref().map(|(_, e)| &**e);
            while let Some(other) = next {
                match peel_expr(other) {
                    Expr::If(inner) => {
                        self.chained.insert(place_of(&inner.if_token));
                        branches.push(Branch::Block(&inner.then_branch));
                        next = inner.else_branch.as_ref().map(|(_, e)| &**e);
                    }
                    last => {
                        branches.push(Branch::Expr(last));
                        next = None;
                    }
                }
            }
            self.choice("if", place, &branches);
        }
        let saved = self.env.clone();
        match peel_expr(&expr.cond) {
            Expr::Let(binding) => {
                self.condition(&binding.expr);
                self.visit_expr(&binding.expr);
                let typed = self.infer(&binding.expr);
                self.bind(&binding.pat, typed);
            }
            other => {
                self.condition(other);
                self.visit_expr(other);
            }
        }
        self.visit_block(&expr.then_branch);
        self.env = saved;
        if let Some((_, other)) = &expr.else_branch {
            self.visit_expr(other);
        }
    }

    fn visit_expr_match(&mut self, expr: &'ast syn::ExprMatch) {
        let branches: Vec<Branch> = expr.arms.iter().map(|arm| Branch::Expr(&arm.body)).collect();
        self.choice("match", place_of(&expr.match_token), &branches);
        self.condition(&expr.expr);
        self.visit_expr(&expr.expr);
        let scrutinee = self.infer(&expr.expr);
        for arm in &expr.arms {
            if let Pat::Guard(guarded) = &arm.pat {
                self.condition(&guarded.guard);
            }
            let saved = self.env.clone();
            self.bind(&arm.pat, scrutinee.clone());
            if let Pat::Guard(guarded) = &arm.pat {
                self.visit_expr(&guarded.guard);
            }
            self.visit_expr(&arm.body);
            self.env = saved;
        }
    }

    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let Expr::Path(p) = peel_expr(&call.func) {
            let full = self.types.scopes[self.module].resolve_path(&p.path);
            let name = full.last().map(String::as_str).unwrap_or_default();
            if SERIALIZING.contains(&name)
                && full.iter().any(|s| FORMATS.contains(&s.as_str()))
                && let Some(arg) = call.args.first()
            {
                self.serialized(arg, place_of(call), true);
            }
            // `Reply::to::<M>(..)`, `Reply::to_named::<M>(..)`.
            let segments = &p.path.segments;
            if segments.len() >= 2
                && segments[segments.len() - 2].ident == "Reply"
                && let Some(last) = segments.last()
                && (last.ident == "to" || last.ident == "to_named")
                && let Some(ty) = first_argument(last)
            {
                let machine = self.type_name(ty);
                self.wire_send(machine);
            }
        }
        syn::visit::visit_expr_call(self, call);
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        let method = call.method.to_string();
        if self.registration(call) {
            return;
        }
        if FLATTENING.contains(&method.as_str()) {
            self.serialized(&call.receiver, place_of(&call.method), false);
        }
        if CHOOSING.contains(&method.as_str()) {
            let found = self.types.builds_in(self.module, |builds| {
                for arg in &call.args {
                    builds.visit_expr(arg);
                }
            });
            if let Some(first) = found.first() {
                self.push(
                    "D5",
                    place_of(&call.method),
                    format!("`{method}` chooses the kernel object `{first}`"),
                    CHOICE_HELP,
                );
            }
        }
        if (method == "send" || method == "send_named")
            && let Some(ty) = call.turbofish.as_ref().and_then(|t| {
                t.args.iter().find_map(|arg| match arg {
                    syn::GenericArgument::Type(ty) => Some(ty),
                    _ => None,
                })
            })
        {
            let machine = self.type_name(ty);
            self.wire_send(machine);
        }
        syn::visit::visit_expr_method_call(self, call);
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        let name = last_ident(&mac.path).unwrap_or_default();
        if name == "json" {
            let mut seen = BTreeSet::new();
            for ident in idents(mac.tokens.clone()) {
                if seen.insert(ident.to_string()) {
                    let path: Expr = Expr::Path(syn::ExprPath {
                        attrs: Vec::new(),
                        qself: None,
                        path: syn::Path::from(ident.clone()),
                    });
                    self.serialized(&path, place_of(&ident), false);
                }
            }
        }
        if name == "matches"
            && let Ok(expr) = mac.parse_body_with(|input: syn::parse::ParseStream| {
                let expr: Expr = input.parse()?;
                let _: proc_macro2::TokenStream = input.parse()?;
                Ok(expr)
            })
        {
            self.condition(&expr);
        }
        syn::visit::visit_macro(self, mac);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_branch_tail_sees_through_blocks() {
        let expr: Expr = syn::parse_quote!({
            let x = 1;
            { Event::A }
        });
        assert_eq!(Branch::Expr(&expr).tail().map(compact).as_deref(), Some("Event::A"));
        let block: Block = syn::parse_quote!({
            send(Event::A);
        });
        assert!(Branch::Block(&block).tail().is_none());
    }
}
