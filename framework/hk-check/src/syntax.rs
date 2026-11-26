//! Small questions about syntax that several checks ask.

use proc_macro2::Span;
use quote::ToTokens;
use syn::parse::{ParseStream, Parser};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::visit::Visit;
use syn::{Attribute, Expr, Meta, Pat, Path, Token, Type};

/// Line (1-based) and column (1-based) of a span.
pub fn place(span: Span) -> (usize, usize) {
    let start = span.start();
    (start.line, start.column + 1)
}

pub fn place_of<T: Spanned>(node: &T) -> (usize, usize) {
    place(node.span())
}

/// Tokens of a node as a string without spaces, for comparing small forms.
pub fn compact<T: ToTokens>(node: &T) -> String {
    node.to_token_stream().to_string().chars().filter(|c| !c.is_whitespace()).collect()
}

/// `#[cfg(test)]`, `#[cfg(any(test, feature = "testing"))]` and the like.
pub fn is_test_cfg(attr: &Attribute) -> bool {
    attr.path().is_ident("cfg") && mentions_test(&attr.meta)
}

fn mentions_test(meta: &Meta) -> bool {
    let text = compact(meta);
    text.contains("test") || text.contains("\"testing\"")
}

pub fn last_ident(path: &Path) -> Option<String> {
    path.segments.last().map(|segment| segment.ident.to_string())
}

pub fn segments(path: &Path) -> Vec<String> {
    path.segments.iter().map(|segment| segment.ident.to_string()).collect()
}

/// One derived trait: its name and whether it is derived only for tests.
pub struct Derived {
    pub name: String,
    pub test_only: bool,
    pub place: (usize, usize),
}

/// Every trait in `derive(..)` and in `cfg_attr(.., derive(..))`.
pub fn derives(attrs: &[Attribute]) -> Vec<Derived> {
    let mut found = Vec::new();
    for attr in attrs {
        if attr.path().is_ident("derive") {
            for path in derive_list(attr) {
                found.push(Derived {
                    name: last_ident(&path).unwrap_or_default(),
                    test_only: false,
                    place: place_of(&path),
                });
            }
        } else if attr.path().is_ident("cfg_attr") {
            let Some((predicate, inner)) = cfg_attr_parts(attr) else { continue };
            let test_only = mentions_test(&predicate);
            for meta in inner {
                if let Meta::List(list) = &meta
                    && list.path.is_ident("derive")
                {
                    let paths = list.parse_args_with(Punctuated::<Path, Token![,]>::parse_terminated);
                    for path in paths.into_iter().flatten() {
                        found.push(Derived {
                            name: last_ident(&path).unwrap_or_default(),
                            test_only,
                            place: place_of(&path),
                        });
                    }
                }
            }
        }
    }
    found
}

fn derive_list(attr: &Attribute) -> Vec<Path> {
    attr.parse_args_with(Punctuated::<Path, Token![,]>::parse_terminated)
        .map(|paths| paths.into_iter().collect())
        .unwrap_or_default()
}

/// The predicate and the attributes of `cfg_attr(predicate, a, b)`.
pub fn cfg_attr_parts(attr: &Attribute) -> Option<(Meta, Vec<Meta>)> {
    attr.parse_args_with(|input: ParseStream| {
        let predicate: Meta = input.parse()?;
        input.parse::<Token![,]>()?;
        let inner = Punctuated::<Meta, Token![,]>::parse_terminated(input)?;
        Ok((predicate, inner.into_iter().collect()))
    })
    .ok()
}

/// `#[serde(try_from = "..")]` or `#[serde(from = "..")]`.
pub fn restores_through_conversion(attrs: &[Attribute]) -> bool {
    attrs.iter().filter(|attr| attr.path().is_ident("serde")).any(|attr| {
        let text = compact(&attr.meta);
        text.contains("try_from=") || text.contains("(from=") || text.contains(",from=")
    })
}

pub fn has_attr(attrs: &[Attribute], name: &str) -> bool {
    attrs.iter().any(|attr| last_ident(attr.path()).as_deref() == Some(name))
}

/// The string arguments of `#[rule("R-1", "R-2")]`.
pub fn rule_ids(attrs: &[Attribute]) -> Option<Vec<(String, (usize, usize))>> {
    let attr = attrs.iter().find(|attr| last_ident(attr.path()).as_deref() == Some("rule"))?;
    let parser = Punctuated::<syn::LitStr, Token![,]>::parse_terminated;
    let ids = parser.parse2(match &attr.meta {
        Meta::List(list) => list.tokens.clone(),
        _ => proc_macro2::TokenStream::new(),
    });
    Some(ids.map(|ids| ids.into_iter().map(|id| (id.value(), place_of(&id))).collect()).unwrap_or_default())
}

/// Every path that names a type inside `ty`, generic arguments included.
pub fn type_paths(ty: &Type) -> Vec<&Path> {
    struct Paths<'a>(Vec<&'a Path>);
    impl<'a> Visit<'a> for Paths<'a> {
        fn visit_type_path(&mut self, node: &'a syn::TypePath) {
            self.0.push(&node.path);
            syn::visit::visit_type_path(self, node);
        }
    }
    let mut paths = Paths(Vec::new());
    paths.visit_type(ty);
    paths.0
}

/// Strips `(..)`, `&..` and groups from a pattern.
pub fn peel_pat(mut pat: &Pat) -> &Pat {
    loop {
        pat = match pat {
            Pat::Paren(inner) => &inner.pat,
            Pat::Reference(inner) => &inner.pat,
            _ => return pat,
        };
    }
}

pub fn peel_expr(mut expr: &Expr) -> &Expr {
    loop {
        expr = match expr {
            Expr::Paren(inner) => &inner.expr,
            Expr::Group(inner) => &inner.expr,
            _ => return expr,
        };
    }
}

/// A binding that catches anything: `state`, `other` (not `Open`, which by naming is a
/// variant or a constant).
pub fn is_catch_all_binding(pat: &Pat) -> bool {
    match pat {
        Pat::Ident(ident) => {
            ident.subpat.is_none() && ident.ident.to_string().starts_with(|c: char| c.is_lowercase() || c == '_')
        }
        _ => false,
    }
}

/// A pattern that throws its value away: `_`, `_name`, `..`.
pub fn discards(pat: &Pat) -> bool {
    match peel_pat(pat) {
        Pat::Wild(_) | Pat::Rest(_) => true,
        Pat::Ident(ident) => ident.subpat.is_none() && ident.ident.to_string().starts_with('_'),
        _ => false,
    }
}

/// The name a call calls: `record` in `record(x)` and in `hk::record(x)`.
pub fn called_name(call: &syn::ExprCall) -> Option<String> {
    match peel_expr(&call.func) {
        Expr::Path(path) => last_ident(&path.path),
        _ => None,
    }
}

/// The type a function returns, if any.
pub fn return_type(sig: &syn::Signature) -> Option<&Type> {
    match &sig.output {
        syn::ReturnType::Type(_, ty) => Some(ty),
        syn::ReturnType::Default => None,
    }
}

/// `Self`, `T`, `Result<Self, E>`, `Option<T>`: whether the function builds `name`. The
/// error type comes back for `Result`.
pub fn builds<'t>(ty: &'t Type, name: &str) -> Option<Option<&'t Type>> {
    let Type::Path(path) = ty else { return None };
    let segment = path.path.segments.last()?;
    let ident = segment.ident.to_string();
    if ident == "Self" || ident == name {
        return Some(None);
    }
    if ident != "Result" && ident != "Option" {
        return None;
    }
    let syn::PathArguments::AngleBracketed(args) = &segment.arguments else { return None };
    let mut types = args.args.iter().filter_map(|arg| match arg {
        syn::GenericArgument::Type(ty) => Some(ty),
        _ => None,
    });
    let first = types.next()?;
    let built = matches!(first, Type::Path(p) if p.path.is_ident("Self") || p.path.is_ident(name));
    built.then(|| types.next())
}

/// Whether a function has a `self` receiver.
pub fn has_receiver(sig: &syn::Signature) -> bool {
    matches!(sig.inputs.first(), Some(syn::FnArg::Receiver(_)))
}
