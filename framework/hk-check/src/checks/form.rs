//! A. The canonical form of decisions and applications (D14, D24, D40, D61).

use syn::visit::Visit;
use syn::{Expr, ImplItemFn, Pat, Stmt};

use super::Sink;
use crate::kernel::{KernelIndex, methods};
use crate::syntax::{called_name, compact, is_catch_all_binding, last_ident, peel_expr, peel_pat, place_of};

const BUILDERS: [&str; 4] = ["record", "ignore", "reject", "no_change"];
const EFFECTS: [&str; 4] = ["emit", "emit_each", "schedule", "cancel"];
/// Macros allowed inside arms: they build data and hide no branching.
const DATA_MACROS: [&str; 2] = ["vec", "format"];

pub fn check(index: &KernelIndex, sink: &mut Sink) {
    for block in index.impls_of("Lifecycle") {
        let file = sink.file_of(block.module);
        for method in methods(&block.item) {
            match method.sig.ident.to_string().as_str() {
                "decide" => decision(index, method, true, &file, sink),
                "decide_new" => decision(index, method, false, &file, sink),
                "evolve" | "created" => application(method, &file, sink),
                _ => {}
            }
        }
    }
    for (module, items) in sink.kernel_code() {
        let file = sink.file_of(module);
        let mut finder = NoChangeFinder::default();
        for item in items {
            finder.visit_item(item);
        }
        for place in finder.calls.into_iter().filter(|p| !finder.with_effects.contains(p)) {
            sink.push(
                "A3",
                &file,
                place,
                "`no_change()` without effects".into(),
                "a decision that changes nothing and does nothing is `ignore()`; add the effect it was meant to have, or write `ignore()`",
            );
        }
    }
}

/// The single `match` of a body, if the body is exactly that.
fn sole_match(method: &ImplItemFn) -> Option<&syn::ExprMatch> {
    match method.block.stmts.as_slice() {
        [Stmt::Expr(expr, None)] => match peel_expr(expr) {
            Expr::Match(found) => Some(found),
            _ => None,
        },
        _ => None,
    }
}

fn decision(index: &KernelIndex, method: &ImplItemFn, with_state: bool, file: &std::path::Path, sink: &mut Sink) {
    let Some(body) = sole_match(method) else {
        sink.push(
            "A4",
            file,
            place_of(&method.sig.ident),
            format!("the body of `{}` is not a single `match`", method.sig.ident),
            "write the decision as one `match` over (state, event); move computations into calculations and conditions into guards",
        );
        return;
    };
    for arm in &body.arms {
        let (pat, guard) = match &arm.pat {
            Pat::Guard(guarded) => (&*guarded.pat, Some(&*guarded.guard)),
            other => (other, None),
        };
        if let Some(guard) = guard {
            check_guard(index, guard, file, sink);
        }
        for case in or_cases(pat) {
            match (with_state, peel_pat(case)) {
                (true, Pat::Tuple(tuple)) if tuple.elems.len() == 2 => {
                    position(&tuple.elems[0], "state", guard.is_some(), file, sink);
                    position(&tuple.elems[1], "event", guard.is_some(), file, sink);
                }
                _ => position(case, "event", guard.is_some(), file, sink),
            }
        }
        let mut branches = Branches { found: Vec::new() };
        branches.visit_expr(&arm.body);
        // A branch is the cause; the arm then does not end with a builder either.
        let branched = !branches.found.is_empty();
        for (place, what) in branches.found {
            sink.push(
                "A4",
                file,
                place,
                format!("{what} inside an arm of a decision"),
                "every choice of a decision is an arm of its `match`: split the arm, with a guard for the condition, or move the computation into a calculation",
            );
        }
        if !branched && !ends_with_builder(&arm.body) {
            sink.push(
                "A4",
                file,
                place_of(&arm.body),
                "an arm of a decision does not end with a decision builder".into(),
                "end every arm with `record(..)`, `ignore()`, `reject(..)` or `no_change()` and their effects, so the transition is visible in the arm",
            );
        }
    }
}

fn or_cases(pat: &Pat) -> Vec<&Pat> {
    match peel_pat(pat) {
        Pat::Or(or) => or.cases.iter().flat_map(or_cases).collect(),
        other => vec![other],
    }
}

/// A1: the state or event position of an arm covers everything.
fn position(pat: &Pat, what: &str, guarded: bool, file: &std::path::Path, sink: &mut Sink) {
    for case in or_cases(pat) {
        let case = peel_pat(case);
        match case {
            Pat::Wild(_) => sink.push(
                "A1",
                file,
                place_of(case),
                format!("a wildcard at the {what} position of a decision"),
                "list every case explicitly, so a new state or event makes the compiler ask what to do with it; a check that holds in every state is an arm with a guard",
            ),
            Pat::Ident(ident) if ident.subpat.is_some() => {
                if let Some((_, inner)) = &ident.subpat {
                    position(inner, what, guarded, file, sink);
                }
            }
            _ if is_catch_all_binding(case) && !guarded => sink.push(
                "A1",
                file,
                place_of(case),
                format!("a binding catches every {what} in a decision"),
                "a binding covers all cases like `_`; list the cases explicitly, or give the arm a guard if the check holds in every case",
            ),
            _ => {}
        }
    }
}

/// A2: a guard is a call of a `#[guard]` function, maybe negated.
fn check_guard(index: &KernelIndex, guard: &Expr, file: &std::path::Path, sink: &mut Sink) {
    let mut expr = peel_expr(guard);
    if let Expr::Unary(unary) = expr
        && matches!(unary.op, syn::UnOp::Not(_))
    {
        expr = peel_expr(&unary.expr);
    }
    let named = match expr {
        Expr::Call(call) => called_name(call).filter(|name| index.guards.contains(name)),
        _ => None,
    };
    if named.is_none() {
        sink.push(
            "A2",
            file,
            place_of(guard),
            "a guard that is not a call of a `#[guard]` function".into(),
            "write the condition as a function marked `#[guard]` and `#[rule(..)]`, and call it in the guard, negated with `!` if needed",
        );
    }
}

fn ends_with_builder(body: &Expr) -> bool {
    let mut expr = peel_expr(body);
    if let Expr::Block(block) = expr {
        match block.block.stmts.last() {
            Some(Stmt::Expr(last, None)) => expr = peel_expr(last),
            _ => return false,
        }
    }
    while let Expr::MethodCall(call) = expr {
        expr = peel_expr(&call.receiver);
    }
    matches!(expr, Expr::Call(call) if called_name(call).is_some_and(|name| BUILDERS.contains(&name.as_str())))
}

/// `if`, `match`, loops and macros that may hide them.
struct Branches {
    found: Vec<((usize, usize), String)>,
}

impl<'a> Visit<'a> for Branches {
    fn visit_expr(&mut self, expr: &'a Expr) {
        let what = match expr {
            Expr::If(_) => Some("an `if`".to_string()),
            Expr::Match(_) => Some("a `match`".to_string()),
            Expr::While(_) | Expr::ForLoop(_) | Expr::Loop(_) => Some("a loop".to_string()),
            Expr::Macro(mac) => last_ident(&mac.mac.path)
                .filter(|name| !DATA_MACROS.contains(&name.as_str()))
                .map(|name| format!("the macro `{name}!`")),
            _ => None,
        };
        if let Some(what) = what {
            self.found.push((place_of(expr), what));
        }
        syn::visit::visit_expr(self, expr);
    }
}

/// A5: an application has no conditions besides its `match`.
fn application(method: &ImplItemFn, file: &std::path::Path, sink: &mut Sink) {
    let mut counter = Applications { matches: Vec::new(), branches: Vec::new() };
    counter.visit_block(&method.block);
    for (place, what) in counter.branches {
        sink.push(
            "A5",
            file,
            place,
            format!("{what} in an application"),
            "an application only says how a recorded change transforms the state; conditions belong to the decision",
        );
    }
    for extra in counter.matches.iter().skip(1) {
        sink.push(
            "A5",
            file,
            place_of(*extra),
            "a second `match` in an application".into(),
            "an application is one `match` over (state, change); conditions belong to the decision",
        );
    }
    let Some(main) = counter.matches.first() else { return };
    let last = main.arms.len().saturating_sub(1);
    for (position, arm) in main.arms.iter().enumerate() {
        if let Pat::Guard(guarded) = &arm.pat {
            sink.push(
                "A5",
                file,
                place_of(&*guarded.guard),
                "a guard in an application".into(),
                "an application has no conditions; the decision chooses, the change carries the result",
            );
        }
        let pat = peel_pat(&arm.pat);
        let wild = matches!(pat, Pat::Wild(_));
        let inconsistent =
            matches!(compact(&*arm.body).as_str(), "Err(InconsistentLog)" | "returnErr(InconsistentLog)");
        if wild && (position != last || !inconsistent) {
            sink.push(
                "A5",
                file,
                place_of(pat),
                "a wildcard arm in an application that is not the last `_ => Err(InconsistentLog)`".into(),
                "list every (state, change) pair the decision records; only the last arm may be `_ => Err(InconsistentLog)`",
            );
        }
        if let Pat::Tuple(tuple) = pat {
            for elem in &tuple.elems {
                if matches!(peel_pat(elem), Pat::Wild(_)) {
                    sink.push(
                        "A5",
                        file,
                        place_of(elem),
                        "a wildcard at a position of an application".into(),
                        "list the states and changes explicitly; only the last arm may be `_ => Err(InconsistentLog)`",
                    );
                }
            }
        }
    }
}

struct Applications<'a> {
    matches: Vec<&'a syn::ExprMatch>,
    branches: Vec<((usize, usize), String)>,
}

impl<'a> Visit<'a> for Applications<'a> {
    fn visit_expr(&mut self, expr: &'a Expr) {
        match expr {
            Expr::Match(found) => self.matches.push(found),
            Expr::If(_) => self.branches.push((place_of(expr), "an `if`".into())),
            Expr::While(_) | Expr::ForLoop(_) | Expr::Loop(_) => self.branches.push((place_of(expr), "a loop".into())),
            Expr::Macro(mac) => {
                if let Some(name) = last_ident(&mac.mac.path).filter(|n| !DATA_MACROS.contains(&n.as_str())) {
                    self.branches.push((place_of(expr), format!("the macro `{name}!`")));
                }
            }
            _ => {}
        }
        syn::visit::visit_expr(self, expr);
    }
}

/// The receiver under any `.because(..)` calls: `no_change().because(..).emit(..)` is
/// `no_change()` with an effect.
fn without_because(expr: &Expr) -> &Expr {
    let mut expr = peel_expr(expr);
    while let Expr::MethodCall(call) = expr
        && call.method == "because"
    {
        expr = peel_expr(&call.receiver);
    }
    expr
}

/// A3: every `no_change()` and those followed by an effect.
#[derive(Default)]
struct NoChangeFinder {
    calls: Vec<(usize, usize)>,
    with_effects: Vec<(usize, usize)>,
}

impl<'a> Visit<'a> for NoChangeFinder {
    fn visit_expr_method_call(&mut self, call: &'a syn::ExprMethodCall) {
        if EFFECTS.contains(&call.method.to_string().as_str())
            && let Expr::Call(inner) = without_because(&call.receiver)
            && called_name(inner).as_deref() == Some("no_change")
        {
            self.with_effects.push(place_of(inner));
        }
        syn::visit::visit_expr_method_call(self, call);
    }

    fn visit_expr_call(&mut self, call: &'a syn::ExprCall) {
        if called_name(call).as_deref() == Some("no_change") && call.args.is_empty() {
            self.calls.push(place_of(call));
        }
        syn::visit::visit_expr_call(self, call);
    }
}
