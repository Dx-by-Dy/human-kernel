//! B1–B5. Kernel types: witnesses, obligations, public types, codecs and what a value
//! shows outside (D29, D40, D41, D58, D59, D61).

use std::collections::HashSet;

use syn::visit::Visit;
use syn::{Expr, Pat, Type, Visibility};

use super::Sink;
use crate::kernel::{KernelIndex, Kind, ObligationSlot, Slot, methods};
use crate::syntax::{
    derives, discards, last_ident, peel_expr, peel_pat, place_of, restores_through_conversion, return_type, type_paths,
};

const OBSERVING: [&str; 7] = ["PartialEq", "Eq", "PartialOrd", "Ord", "Hash", "Debug", "Display"];
const PRIMITIVES: [&str; 17] = [
    "bool", "char", "str", "String", "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128",
    "isize", "f64",
];

pub fn check(index: &KernelIndex, sink: &mut Sink) {
    witnesses_do_not_copy(index, sink);
    public_types_have_a_kind(index, sink);
    restored_through_constructors(index, sink);
    values_stay_closed(index, sink);
    obligations_are_kept(index, sink);
}

/// B1.
fn witnesses_do_not_copy(index: &KernelIndex, sink: &mut Sink) {
    for (ty, def) in index.types.iter().enumerate().filter(|(t, _)| index.has(*t, Kind::Witness)) {
        let file = sink.file_of(def.module);
        for derived in derives(def.attrs()).into_iter().filter(|d| d.name == "Clone" || d.name == "Copy") {
            sink.push(
                "B1",
                &file,
                derived.place,
                format!("the witness `{}` derives `{}`", def.name, derived.name),
                "a witness proves where it came from and is used at most once; pass it on by value instead of copying it",
            );
        }
        for block in index.impls.iter().filter(|b| b.self_type == Some(ty)) {
            if let Some(name) = block.trait_name.as_deref().filter(|n| *n == "Clone" || *n == "Copy") {
                sink.push(
                    "B1",
                    &sink.file_of(block.module),
                    place_of(&block.item.self_ty),
                    format!("the witness `{}` implements `{name}`", def.name),
                    "a witness proves where it came from and is used at most once; pass it on by value instead of copying it",
                );
            }
        }
    }
}

/// B3.
fn public_types_have_a_kind(index: &KernelIndex, sink: &mut Sink) {
    for (ty, def) in index.types.iter().enumerate() {
        if def.public && index.kinds[ty].is_empty() {
            sink.push(
                "B3",
                &sink.file_of(def.module),
                def.place,
                format!("the public type `{}` is none of the kinds of a kernel", def.name),
                "declare what it is (`impl Value`, `Witness`, `Identity`, `Payload` or `Contract`), make it part of a machine, or make it `pub(crate)` so the shell cannot look inside",
            );
        }
    }
}

/// B4.
fn restored_through_constructors(index: &KernelIndex, sink: &mut Sink) {
    for (ty, def) in index.types.iter().enumerate().filter(|(t, _)| index.is_domain(*t)) {
        let constructors = index.constructors(ty);
        let public = constructors.iter().any(|c| matches!(c.vis, Visibility::Public(_)));
        if !public {
            continue;
        }
        let file = sink.file_of(def.module);
        for block in index.impls_of("Deserialize").filter(|b| b.self_type == Some(ty)) {
            sink.push(
                "B4",
                &sink.file_of(block.module),
                place_of(&block.item.self_ty),
                format!("`{}` implements `Deserialize` by hand", def.name),
                "derive `Deserialize` with `#[serde(try_from = \"..\")]` and implement `TryFrom` through the constructor, so stored data passes the same checks as input",
            );
        }
        if !derives(def.attrs()).iter().any(|d| d.name == "Deserialize") {
            continue;
        }
        if !restores_through_conversion(def.attrs()) {
            sink.push(
                "B4",
                &file,
                def.place,
                format!("`{}` has a public constructor but deserializes without it", def.name),
                "add `#[serde(try_from = \"..\")]` (or `from` for a constructor that cannot fail) and implement it through the constructor, so stored data passes the same checks as input",
            );
            continue;
        }
        let names: Vec<String> = constructors.iter().map(|c| c.sig.ident.to_string()).collect();
        let conversions: Vec<_> = index
            .impls
            .iter()
            .filter(|b| b.self_type == Some(ty) && matches!(b.trait_name.as_deref(), Some("TryFrom" | "From")))
            .collect();
        let calls_constructor = conversions.iter().any(|block| {
            let mut calls = ConstructorCalls { type_name: &def.name, names: &names, found: false };
            calls.visit_item_impl(&block.item);
            calls.found
        });
        if !calls_constructor {
            sink.push(
                "B4",
                &file,
                def.place,
                format!("the `TryFrom` or `From` of `{}` does not call its constructor", def.name),
                "the conversion serde uses must call the same constructor as input does (`Self::decode(..)`), so stored data passes the same checks",
            );
        }
    }
}

struct ConstructorCalls<'a> {
    type_name: &'a str,
    names: &'a [String],
    found: bool,
}

impl<'a> Visit<'a> for ConstructorCalls<'_> {
    fn visit_expr_path(&mut self, path: &'a syn::ExprPath) {
        let segments: Vec<String> = path.path.segments.iter().map(|s| s.ident.to_string()).collect();
        if let [.., owner, name] = segments.as_slice()
            && (owner == "Self" || owner == self.type_name)
            && self.names.contains(name)
        {
            self.found = true;
        }
        syn::visit::visit_expr_path(self, path);
    }
}

/// B5. Command data is transparent by definition and is left out.
fn values_stay_closed(index: &KernelIndex, sink: &mut Sink) {
    let closed = |ty: usize| index.is_domain(ty) && !index.has(ty, Kind::Payload) && !index.has(ty, Kind::Contract);
    for (ty, def) in index.types.iter().enumerate().filter(|(t, _)| closed(*t)) {
        let file = sink.file_of(def.module);
        for field in def.fields().into_iter().filter(|f| matches!(f.vis, Visibility::Public(_))) {
            sink.push(
                "B5",
                &file,
                place_of(field),
                format!("a public field of the domain type `{}`", def.name),
                "fields of domain types are private (`pub(crate)` at most), so the shell moves the value without looking inside",
            );
        }
        for block in index.impls.iter().filter(|b| b.self_type == Some(ty)) {
            if let Some(name) = block.trait_name.as_deref().filter(|n| OBSERVING.contains(n)) {
                sink.push(
                    "B5",
                    &sink.file_of(block.module),
                    place_of(&block.item.self_ty),
                    format!("the domain type `{}` implements `{name}` outside tests", def.name),
                    "observing traits on domain types exist only for scenarios: put the impl under `#[cfg(any(test, feature = \"testing\"))]`",
                );
            }
        }
        if !index.has(ty, Kind::Value) {
            continue;
        }
        for block in index.inherent().filter(|b| b.self_type == Some(ty)) {
            for method in methods(&block.item) {
                let public = matches!(method.vis, Visibility::Public(_));
                if public
                    && crate::syntax::has_receiver(&method.sig)
                    && return_type(&method.sig).is_some_and(is_primitive)
                {
                    sink.push(
                        "B5",
                        &sink.file_of(block.module),
                        place_of(&method.sig.ident),
                        format!("the public method `{}` turns the value `{}` into a primitive", method.sig.ident, def.name),
                        "the shell must not look inside a domain value; make the method `pub(crate)`, and give the shell a contract or a command with the data it needs",
                    );
                }
            }
        }
    }
}

fn is_primitive(ty: &Type) -> bool {
    let paths = type_paths(ty);
    let mut names = paths.iter().filter_map(|p| last_ident(p));
    let reference_to_str =
        matches!(ty, Type::Reference(r) if matches!(&*r.elem, Type::Path(p) if p.path.is_ident("str")));
    reference_to_str
        || names.all(|n| PRIMITIVES.contains(&n.as_str()) || n == "Option" || n == "Vec") && !paths.is_empty()
}

/// B2. Without types the tool cannot tell what `let _ = x` throws away, so it forbids
/// the forms that throw away anything, and patterns that skip an obligation field.
fn obligations_are_kept(index: &KernelIndex, sink: &mut Sink) {
    for (module, items) in sink.kernel_code() {
        let file = sink.file_of(module);
        let mut finder =
            Discards { index, found: Vec::new(), references: Vec::new(), borrowed: HashSet::new(), by_ref: false };
        for item in items {
            finder.visit_item(item);
        }
        for (place, message, help) in finder.found {
            sink.push("B2", &file, place, message, help);
        }
    }
}

struct Discards<'i> {
    index: &'i KernelIndex,
    found: Vec<((usize, usize), String, &'static str)>,
    /// Per function: parameters passed by reference, `self` for `&self`.
    references: Vec<HashSet<String>>,
    /// Places of patterns matched against a reference: `_` there throws nothing away.
    borrowed: HashSet<(usize, usize)>,
    by_ref: bool,
}

impl<'a> Visit<'a> for Discards<'_> {
    fn visit_signature(&mut self, sig: &'a syn::Signature) {
        let mut names = HashSet::new();
        for input in &sig.inputs {
            match input {
                syn::FnArg::Receiver(receiver) if matches!(receiver.kind, syn::ReceiverKind::Reference(..)) => {
                    _ = names.insert("self".to_string())
                }
                syn::FnArg::Typed(typed) if matches!(&*typed.ty, Type::Reference(_)) => {
                    if let Pat::Ident(ident) = peel_pat(&typed.pat) {
                        names.insert(ident.ident.to_string());
                    }
                }
                _ => {}
            }
        }
        if let Some(last) = self.references.last_mut() {
            *last = names;
        }
        syn::visit::visit_signature(self, sig);
    }

    fn visit_item_fn(&mut self, item: &'a syn::ItemFn) {
        self.references.push(HashSet::new());
        syn::visit::visit_item_fn(self, item);
        self.references.pop();
    }

    fn visit_impl_item_fn(&mut self, item: &'a syn::ImplItemFn) {
        self.references.push(HashSet::new());
        syn::visit::visit_impl_item_fn(self, item);
        self.references.pop();
    }

    fn visit_expr_match(&mut self, node: &'a syn::ExprMatch) {
        for arm in &node.arms {
            let pat = match &arm.pat {
                Pat::Guard(guarded) => &*guarded.pat,
                other => other,
            };
            self.mark_borrowed(&node.expr, pat);
        }
        syn::visit::visit_expr_match(self, node);
    }

    fn visit_expr_let(&mut self, node: &'a syn::ExprLet) {
        self.mark_borrowed(&node.expr, &node.pat);
        syn::visit::visit_expr_let(self, node);
    }
    fn visit_local(&mut self, local: &'a syn::Local) {
        if matches!(peel_pat(&local.pat), Pat::Wild(_)) {
            self.found.push((
                place_of(&local.pat),
                "`let _ =` in a kernel".into(),
                "the kernel has no values to throw away, and an obligation thrown away is lost; keep the value or hand it on",
            ));
        }
        syn::visit::visit_local(self, local);
    }

    fn visit_expr_call(&mut self, call: &'a syn::ExprCall) {
        if let Expr::Path(path) = &*call.func {
            let segments: Vec<String> = path.path.segments.iter().map(|s| s.ident.to_string()).collect();
            let dropping = match segments.as_slice() {
                [only] => only == "drop",
                [.., module, name] => module == "mem" && (name == "drop" || name == "forget"),
                [] => false,
            };
            if dropping {
                self.found.push((
                    place_of(call),
                    format!("`{}` in a kernel", segments.join("::")),
                    "an obligation must be kept or handed on; a kernel has no reason to drop values by hand",
                ));
            }
        }
        syn::visit::visit_expr_call(self, call);
    }

    fn visit_pat(&mut self, pat: &'a Pat) {
        let outer = self.by_ref;
        self.by_ref |= self.borrowed.contains(&place_of(pat));
        if self.by_ref {
            syn::visit::visit_pat(self, pat);
            self.by_ref = outer;
            return;
        }
        match pat {
            Pat::TupleStruct(tuple) => {
                for slot in self.slots(&tuple.path) {
                    let Slot::Index(wanted) = slot.field else { continue };
                    let elems: Vec<&Pat> = tuple.elems.iter().collect();
                    if let Some(found) = elem_at(&elems, wanted, slot.count)
                        && discards(found)
                    {
                        self.found.push(skipped(found));
                    }
                }
            }
            Pat::Struct(fields) => {
                for slot in self.slots(&fields.path) {
                    let Slot::Name(wanted) = &slot.field else { continue };
                    let named =
                        fields.fields.iter().find(|f| matches!(&f.member, syn::Member::Named(n) if n == wanted));
                    match named {
                        Some(field) if discards(&field.pat) => self.found.push(skipped(&field.pat)),
                        None if fields.rest.is_some() => self.found.push(skipped_by_rest(pat, wanted)),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        syn::visit::visit_pat(self, pat);
        self.by_ref = outer;
    }
}

impl<'i> Discards<'i> {
    /// Marks the parts of `pat` that match a reference in `scrutinee`.
    fn mark_borrowed(&mut self, scrutinee: &Expr, pat: &Pat) {
        let pat = peel_pat(pat);
        if let Pat::Or(or) = pat {
            for case in &or.cases {
                self.mark_borrowed(scrutinee, case);
            }
            return;
        }
        match (peel_expr(scrutinee), pat) {
            (Expr::Tuple(values), Pat::Tuple(patterns)) => {
                for (value, pattern) in values.elems.iter().zip(&patterns.elems) {
                    self.mark_borrowed(value, pattern);
                }
            }
            (value, pattern) if self.is_reference(value) => _ = self.borrowed.insert(place_of(pattern)),
            _ => {}
        }
    }

    /// `&x`, a parameter passed by reference, or a field of one.
    fn is_reference(&self, expr: &Expr) -> bool {
        match peel_expr(expr) {
            Expr::Reference(_) => true,
            Expr::Path(path) => path
                .path
                .get_ident()
                .is_some_and(|ident| self.references.last().is_some_and(|names| names.contains(&ident.to_string()))),
            Expr::Field(field) => self.is_reference(&field.base),
            _ => false,
        }
    }

    fn slots(&self, path: &syn::Path) -> Vec<&'i ObligationSlot> {
        let segments: Vec<String> = path.segments.iter().map(|s| s.ident.to_string()).collect();
        let Some(name) = segments.last() else { return Vec::new() };
        let owner = segments.len().checked_sub(2).map(|i| segments[i].clone());
        let index: &'i KernelIndex = self.index;
        let Some(slots) = index.obligation_slots.get(name) else { return Vec::new() };
        slots
            .iter()
            .filter(|slot| match (&owner, &slot.owner) {
                (Some(written), Some(declared)) => written == declared || written == "Self",
                _ => true,
            })
            .collect()
    }
}

/// The pattern that matches field `wanted` of `count`, `..` included.
fn elem_at<'p>(elems: &[&'p Pat], wanted: usize, count: usize) -> Option<&'p Pat> {
    match elems.iter().position(|p| matches!(p, Pat::Rest(_))) {
        None => elems.get(wanted).copied(),
        Some(rest) => {
            let after = elems.len() - rest - 1;
            if wanted < rest {
                elems.get(wanted).copied()
            } else if wanted >= count.saturating_sub(after) {
                elems.get(rest + 1 + wanted - (count - after)).copied()
            } else {
                elems.get(rest).copied()
            }
        }
    }
}

fn skipped(pat: &Pat) -> ((usize, usize), String, &'static str) {
    (
        place_of(pat),
        "a pattern skips a field that holds an obligation".into(),
        "an obligation must be kept or handed on: bind it by name and pass it to the change or a command",
    )
}

fn skipped_by_rest(pat: &Pat, field: &str) -> ((usize, usize), String, &'static str) {
    (
        place_of(pat),
        format!("`..` skips the field `{field}` that holds an obligation"),
        "an obligation must be kept or handed on: bind it by name and pass it to the change or a command",
    )
}
