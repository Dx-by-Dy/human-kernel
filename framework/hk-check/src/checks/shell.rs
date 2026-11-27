//! D1–D4. What the shell may not do with the kernel (D35, D42, D58, D61). D5–D7,
//! which follow values inside functions, are in [`super::flow`].

use syn::visit::Visit;
use syn::{Expr, Pat, Type};

use super::{Sink, manifest_place};
use crate::kernel::{KernelIndex, Kind};
use crate::names::Scope;
use crate::source::Crate;
use crate::syntax::{derives, last_ident, peel_expr, place_of, segments, type_paths};

/// Crates that talk to a database. The framework connects storage (D60, D61, item 4).
const DATABASES: [&str; 9] =
    ["rusqlite", "sqlx", "diesel", "postgres", "tokio-postgres", "sea-orm", "mysql", "redis", "sqlite"];
/// Keyword pairs that make a string literal SQL: in capitals, or in lower case with one
/// of `SQL_SIGNS`, so prose like "select a plan from the list" passes.
const SQL: [(&str, &str); 8] = [
    ("select ", " from "),
    ("insert into ", ""),
    ("update ", " set "),
    ("delete from ", ""),
    ("create table ", ""),
    ("create index ", ""),
    ("drop table ", ""),
    ("alter table ", ""),
];
const SQL_SIGNS: [&str; 9] = [" where ", "*", "?", "$1", " values", " join ", " order by ", " group by ", ";"];
/// Crates whose functions deserialize.
pub(crate) const FORMATS: [&str; 10] = [
    "serde",
    "serde_json",
    "postcard",
    "toml",
    "serde_yaml",
    "serde_urlencoded",
    "bincode",
    "ciborium",
    "rmp_serde",
    "json5",
];
const DESERIALIZING: [&str; 6] = ["from_str", "from_slice", "from_reader", "from_value", "from_bytes", "deserialize"];
/// Methods between a deserializing call and the `let` that names its type.
const UNWRAPPING: [&str; 7] = ["map_err", "context", "with_context", "ok", "unwrap", "expect", "unwrap_or_default"];
/// Extractors of web frameworks that deserialize their argument.
const EXTRACTORS: [&str; 4] = ["Json", "Form", "Query", "Path"];

pub struct Kernels<'a> {
    pub list: Vec<(&'a Crate, &'a KernelIndex)>,
}

impl Kernels<'_> {
    /// The kernel and its type a full path from the shell names, if any.
    pub(crate) fn type_at(&self, path: &[String]) -> Option<(&KernelIndex, usize)> {
        self.type_in(path).map(|(kernel, found)| (self.list[kernel].1, found))
    }

    /// Like `type_at`, with the position of the kernel in the list.
    pub(crate) fn type_in(&self, path: &[String]) -> Option<(usize, usize)> {
        let (first, rest) = path.split_first()?;
        let kernel = self.list.iter().position(|(krate, _)| &krate.lib == first)?;
        let index = self.list[kernel].1;
        let inside: Vec<String> = std::iter::once("crate".to_string()).chain(rest.iter().cloned()).collect();
        let found = index.lookup_resolved(&inside).or_else(|| index.unique_name(path.last()?))?;
        Some((kernel, found))
    }

    pub(crate) fn is_kernel_path(&self, path: &[String]) -> bool {
        path.first().is_some_and(|first| self.list.iter().any(|(krate, _)| &krate.lib == first))
    }

    /// A free function of a kernel a full path from the shell names: the kernel, the
    /// module the function is in and its signature.
    pub(crate) fn function_at(&self, path: &[String]) -> Option<(usize, usize, &syn::Signature)> {
        let (first, rest) = path.split_first()?;
        let (name, modules) = rest.split_last()?;
        let kernel = self.list.iter().position(|(krate, _)| &krate.lib == first)?;
        let krate = self.list[kernel].0;
        let inside: Vec<String> = std::iter::once("crate".to_string()).chain(modules.iter().cloned()).collect();
        krate.modules.iter().enumerate().filter(|(_, m)| !m.test && m.path == inside).find_map(|(module, m)| {
            m.items.iter().find_map(|item| match item {
                syn::Item::Fn(function) if function.sig.ident == name => Some((kernel, module, &function.sig)),
                _ => None,
            })
        })
    }
}

pub fn check(krate: &Crate, kernels: &Kernels, sink: &mut Sink) {
    databases(krate, sink);
    for (module_index, module) in krate.modules.iter().enumerate() {
        let file = sink.file_of(module_index);
        let scope = Scope::of(module);
        for (glob, place) in &scope.globs {
            if kernels.is_kernel_path(glob) {
                sink.push(
                    "D3",
                    &file,
                    *place,
                    "a glob import from the kernel".into(),
                    "import kernel types by name, so the check can tell which types the shell handles",
                );
            }
        }
        let mut visitor =
            ShellVisitor { kernels, scope: &scope, test: module.test, found: Vec::new(), named: Vec::new() };
        for item in &module.items {
            visitor.visit_item(item);
        }
        for (check, place, message, help) in visitor.found {
            sink.push(check, &file, place, message, help);
        }
    }
}

/// D1: database crates in the manifest.
fn databases(krate: &Crate, sink: &mut Sink) {
    for section in ["dependencies", "build-dependencies"] {
        let Some(table) = krate.manifest.get(section).and_then(|d| d.as_table()) else { continue };
        for (name, spec) in table {
            let package = spec.get("package").and_then(|p| p.as_str()).unwrap_or(name);
            if DATABASES.contains(&package) {
                sink.push(
                    "D1",
                    &krate.manifest_path.clone(),
                    manifest_place(&krate.manifest_text, name),
                    format!("the shell depends on the database crate `{package}`"),
                    "the shell does not talk to a database: the driver stores entities, and queries come from the kernel",
                );
            }
        }
    }
}

type Found = (&'static str, (usize, usize), String, &'static str);

struct ShellVisitor<'a> {
    kernels: &'a Kernels<'a>,
    scope: &'a Scope,
    test: bool,
    found: Vec<Found>,
    /// Places of deserializing calls whose target type a `let` names.
    named: Vec<(usize, usize)>,
}

impl ShellVisitor<'_> {
    /// Kernel types inside `ty` that the shell may not deserialize: everything but
    /// identity types, kinds of entities and types restored through their constructor.
    fn forbidden_in(&self, ty: &Type) -> Vec<String> {
        type_paths(ty)
            .into_iter()
            .filter_map(|path| {
                let full = self.scope.resolve_path(path);
                let (index, found) = self.kernels.type_at(&full)?;
                let def = &index.types[found];
                let allowed = index.has(found, Kind::Identity)
                    || index.has(found, Kind::EntityKind)
                    || crate::syntax::restores_through_conversion(def.attrs());
                (!allowed).then(|| def.name.clone())
            })
            .collect()
    }

    fn deserializes(&mut self, ty: &Type, place: (usize, usize)) {
        for name in self.forbidden_in(ty) {
            self.found.push((
                "D3",
                place,
                format!("the shell deserializes the kernel type `{name}`"),
                "only values restored through their kernel decoder (`serde(try_from)`) and identifiers may come from outside; decode each value and build the event in the handler",
            ));
        }
    }

    /// The deserializing call inside an initializer: `serde_json::from_str(..)?`.
    fn deserializing_call<'e>(&self, expr: &'e Expr) -> Option<&'e syn::ExprCall> {
        let mut expr = peel_expr(expr);
        loop {
            expr = match expr {
                Expr::Try(inner) => peel_expr(&inner.expr),
                Expr::Await(inner) => peel_expr(&inner.base),
                Expr::MethodCall(call) if UNWRAPPING.contains(&call.method.to_string().as_str()) => {
                    peel_expr(&call.receiver)
                }
                Expr::Call(call) if self.is_deserializing(call) => return Some(call),
                _ => return None,
            };
        }
    }

    fn is_deserializing(&self, call: &syn::ExprCall) -> bool {
        let Expr::Path(path) = peel_expr(&call.func) else { return false };
        let full = self.scope.resolve_path(&path.path);
        let Some(name) = full.last() else { return false };
        if !DESERIALIZING.contains(&name.as_str()) {
            return false;
        }
        full.iter().any(|s| FORMATS.contains(&s.as_str()) || s == "Deserialize")
            || (name == "deserialize" && full.len() >= 2)
    }

    /// The type named on the call itself: `from_str::<T>` or `T::deserialize`.
    fn named_on_call(call: &syn::ExprCall) -> Option<Type> {
        let Expr::Path(path) = peel_expr(&call.func) else { return None };
        let last = path.path.segments.last()?;
        if let syn::PathArguments::AngleBracketed(args) = &last.arguments {
            return args.args.iter().find_map(|arg| match arg {
                syn::GenericArgument::Type(ty) => Some(ty.clone()),
                _ => None,
            });
        }
        let count = path.path.segments.len();
        if last.ident == "deserialize" && count >= 2 {
            let owner = path.path.segments.iter().take(count - 1).cloned().collect();
            let owner = syn::Path { leading_colon: None, segments: owner };
            if last_ident(&owner).as_deref() != Some("Deserialize") {
                return Some(Type::Path(syn::TypePath { attrs: Vec::new(), qself: None, path: owner }));
            }
        }
        None
    }

    /// D4: a pattern names a variant of a kernel enum.
    fn variant_path(&mut self, path: &syn::Path) {
        let full = self.scope.resolve_path(path);
        if full.len() < 2 || !self.kernels.is_kernel_path(&full) {
            return;
        }
        let owner = &full[..full.len() - 1];
        if let Some((index, found)) = self.kernels.type_at(owner)
            && matches!(index.types[found].item, syn::Item::Enum(_))
        {
            self.found.push((
                "D4",
                place_of(path),
                format!("the shell branches on `{}`, a variant of the kernel type `{}`", full.join("::"), index.types[found].name),
                "the shell does not branch on kernel types: a rejection becomes a response through its `code()`, commands are dispatched by the framework, and what a client may do comes from a contract",
            ));
        }
    }
}

impl<'a> Visit<'a> for ShellVisitor<'_> {
    fn visit_path(&mut self, path: &'a syn::Path) {
        if path.segments.iter().any(|s| s.ident == "__driver") {
            self.found.push((
                "D2",
                place_of(path),
                "the shell uses `__driver`".into(),
                "`__driver` belongs to the framework's driver and simulator; the shell talks to the driver through its public API",
            ));
        }
        syn::visit::visit_path(self, path);
    }

    fn visit_use_tree(&mut self, tree: &'a syn::UseTree) {
        let name = match tree {
            syn::UseTree::Path(p) => Some(&p.ident),
            syn::UseTree::Name(n) => Some(&n.ident),
            syn::UseTree::Rename(r) => Some(&r.ident),
            _ => None,
        };
        if name.is_some_and(|n| n == "__driver") {
            self.found.push((
                "D2",
                place_of(tree),
                "the shell uses `__driver`".into(),
                "`__driver` belongs to the framework's driver and simulator; the shell talks to the driver through its public API",
            ));
        }
        syn::visit::visit_use_tree(self, tree);
    }

    fn visit_local(&mut self, local: &'a syn::Local) {
        if let (Pat::Type(typed), Some(init)) = (&local.pat, &local.init)
            && let Some(call) = self.deserializing_call(&init.expr)
        {
            self.named.push(place_of(call));
            if Self::named_on_call(call).is_none() {
                self.deserializes(&typed.ty, place_of(&*typed.ty));
            }
        }
        syn::visit::visit_local(self, local);
    }

    fn visit_expr_call(&mut self, call: &'a syn::ExprCall) {
        if self.is_deserializing(call) {
            match Self::named_on_call(call) {
                Some(ty) => self.deserializes(&ty, place_of(call)),
                None if !self.named.contains(&place_of(call)) => self.found.push((
                    "D3",
                    place_of(call),
                    "a deserializing call without a named target type".into(),
                    "name the type (`serde_json::from_str::<Request>(..)` or `let request: Request = ..`), so the check can see it is not a kernel type",
                )),
                None => {}
            }
        }
        syn::visit::visit_expr_call(self, call);
    }

    fn visit_signature(&mut self, sig: &'a syn::Signature) {
        for input in &sig.inputs {
            let syn::FnArg::Typed(typed) = input else { continue };
            for path in type_paths(&typed.ty) {
                let Some(segment) = path.segments.last() else { continue };
                let wrapper = segment.ident.to_string();
                let syn::PathArguments::AngleBracketed(args) = &segment.arguments else { continue };
                let from_framework = self.scope.resolve_path(path).first().is_some_and(|s| s.starts_with("hk"));
                if !EXTRACTORS.contains(&wrapper.as_str()) || from_framework {
                    continue;
                }
                for arg in &args.args {
                    if let syn::GenericArgument::Type(inner) = arg {
                        self.deserializes(inner, place_of(inner));
                    }
                }
            }
        }
        syn::visit::visit_signature(self, sig);
    }

    fn visit_item_struct(&mut self, item: &'a syn::ItemStruct) {
        if derives(&item.attrs).iter().any(|d| d.name == "Deserialize") {
            for field in &item.fields {
                self.deserializes(&field.ty, place_of(&field.ty));
            }
        }
        syn::visit::visit_item_struct(self, item);
    }

    fn visit_item_enum(&mut self, item: &'a syn::ItemEnum) {
        if derives(&item.attrs).iter().any(|d| d.name == "Deserialize") {
            for field in item.variants.iter().flat_map(|v| v.fields.iter()) {
                self.deserializes(&field.ty, place_of(&field.ty));
            }
        }
        syn::visit::visit_item_enum(self, item);
    }

    fn visit_pat(&mut self, pat: &'a Pat) {
        if !self.test {
            match pat {
                Pat::TupleStruct(p) => self.variant_path(&p.path),
                Pat::Struct(p) => self.variant_path(&p.path),
                Pat::Path(p) => self.variant_path(&p.path),
                Pat::Ident(ident)
                    if ident.subpat.is_none() && ident.ident.to_string().starts_with(char::is_uppercase) =>
                {
                    let path = syn::Path::from(ident.ident.clone());
                    self.variant_path(&path);
                }
                _ => {}
            }
        }
        syn::visit::visit_pat(self, pat);
    }

    fn visit_lit_str(&mut self, lit: &'a syn::LitStr) {
        if !self.test && looks_like_sql(&lit.value()) {
            self.found.push((
                "D1",
                place_of(lit),
                "SQL in the shell".into(),
                "the shell does not write SQL: the driver stores entities, and queries come from the kernel",
            ));
        }
        syn::visit::visit_lit_str(self, lit);
    }

    fn visit_macro(&mut self, mac: &'a syn::Macro) {
        if !self.test
            && segments(&mac.path).last().is_some_and(|n| n == "include_str")
            && mac.tokens.to_string().contains(".sql")
        {
            self.found.push((
                "D1",
                place_of(mac),
                "SQL in the shell".into(),
                "the shell does not write SQL: the driver stores entities, and queries come from the kernel",
            ));
        }
        syn::visit::visit_macro(self, mac);
    }
}

fn looks_like_sql(text: &str) -> bool {
    let text = format!(" {} ", text.split_whitespace().collect::<Vec<_>>().join(" "));
    let has = |text: &str, first: &str, second: &str| {
        text.find(&format!(" {first}")).is_some_and(|at| second.is_empty() || text[at..].contains(second))
    };
    let lower = text.to_lowercase();
    SQL.iter().any(|(first, second)| {
        has(&text, &first.to_uppercase(), &second.to_uppercase())
            || (has(&lower, first, second) && SQL_SIGNS.iter().any(|sign| lower.contains(sign)))
    })
}
