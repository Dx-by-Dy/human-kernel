//! E1–E5. Rule marks: they name rules that exist, marks of the model have their
//! entries, the reviewer gets the list of those marks, the elements that need a mark
//! have one, and no mark hides in a comment (D10, D39, D40, D61, item 5, D65).
//!
//! A mark is `#[rule(..)]` on an item or `.because(..)` on the builder in an arm of a
//! decision. A comment that looks like a mark (`// R-ORD-2: ...`) is an error: nothing
//! reads it at run time, so it would say one thing while the trace says another.

use std::collections::BTreeSet;

use syn::visit::Visit;
use syn::{Expr, Item, Lit, Visibility};

use super::Sink;
use crate::kernel::{KernelIndex, methods};
use crate::report::{Cited, ModelMark};
use crate::source::Crate;
use crate::syntax::{compact, has_receiver, peel_expr, place_of, rule_ids};

/// What the marks are checked against: the IDs of the requirements and the text of
/// the questions file. `None` when the file is missing.
pub struct Sources {
    pub rules: Option<BTreeSet<String>>,
    pub questions: Option<String>,
}

#[derive(PartialEq, Eq)]
enum Id {
    Rule,
    Model,
}

/// `R-ORD-2`: a rule ID, not a mark of the model.
pub fn is_rule_id(id: &str) -> bool {
    kind_of(id) == Some(Id::Rule)
}

fn kind_of(id: &str) -> Option<Id> {
    let numbered = |rest: &str| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit());
    if let Some(rest) = id.strip_prefix("PROPOSED-").or_else(|| id.strip_prefix("QUESTION-")) {
        return numbered(rest).then_some(Id::Model);
    }
    let mut parts = id.splitn(3, '-');
    match (parts.next(), parts.next(), parts.next()) {
        (Some("R"), Some(area), Some(number))
            if !area.is_empty() && area.chars().all(|c| c.is_ascii_uppercase()) && numbered(number) =>
        {
            Some(Id::Rule)
        }
        _ => None,
    }
}

/// Every rule ID in a text: `R-ORD-2`.
pub fn rule_ids_in(text: &str) -> BTreeSet<String> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .filter(|word| kind_of(word) == Some(Id::Rule))
        .map(str::to_string)
        .collect()
}

pub fn check(krate: &Crate, index: &KernelIndex, sources: &Sources, sink: &mut Sink) {
    let mut found: Vec<(usize, (usize, usize), String, String)> = Vec::new();
    // Marks in `#[rule(..)]`.
    for (module, items) in sink.kernel_code() {
        let mut collector = RuleAttrs { found: Vec::new() };
        for item in items {
            collector.visit_item(item);
        }
        for (place, id, text) in collector.found {
            found.push((krate.modules[module].file, place, id, text));
        }
    }
    // Marks in `.because(..)`.
    for (module, items) in sink.kernel_code() {
        let mut collector = BecauseCalls::default();
        for item in items {
            collector.visit_item(item);
        }
        for (place, id, text) in collector.found {
            found.push((krate.modules[module].file, place, id, text));
        }
        let file = sink.file_of(module);
        for place in collector.not_literal {
            sink.push(
                "E1",
                &file,
                place,
                "`because` without a string literal".into(),
                "write the rule ID itself, `.because(\"R-ORD-2\")`, so the tool can check it against the requirements",
            );
        }
    }
    // Comments that look like marks: `// R-ORD-2, R-ORD-3: ...`.
    for file in crate::source::code_files(krate) {
        let source = &krate.files[file];
        for (number, line) in source.text.lines().enumerate() {
            let line_number = number + 1;
            if source.is_test_line(line_number) {
                continue;
            }
            if let Some((ids, _)) = comment_mark(line) {
                let column = line.len() - line.trim_start().len() + 1;
                sink.push(
                    "E5",
                    &source.path,
                    (line_number, column),
                    format!("a rule mark in a comment: {}", ids.join(", ")),
                    "a comment is not a mark: on an arm of a decision write `.because(\"R-...\")` on its builder, on an item `#[rule(\"R-...\")]`; keep the explanation as a comment without the ID",
                );
            }
        }
    }
    for (file, place, id, text) in found {
        let path = krate.files[file].path.clone();
        match kind_of(&id) {
            None => sink.push(
                "E1",
                &path,
                place,
                format!("`{id}` is not a rule ID"),
                "a rule mark names rule IDs from the requirements (`R-ORD-2`) or marks of the model (`PROPOSED-1`, `QUESTION-2`)",
            ),
            Some(Id::Rule) => {
                sink.element(Cited { rule: id.clone(), file: path.clone(), line: place.0, text: text.clone() });
                if let Some(rules) = &sources.rules
                    && !rules.contains(&id)
                {
                    sink.push(
                        "E1",
                        &path,
                        place,
                        format!("the rule `{id}` is not in the requirements"),
                        "never invent rule IDs: if no rule covers the case, write an entry in QUESTIONS.md and mark it `PROPOSED-n` or `QUESTION-n`",
                    );
                }
            }
            Some(Id::Model) => {
                let number = id.rsplit('-').next().unwrap_or_default();
                let entered = sources.questions.as_deref().is_some_and(|text| has_entry(text, &id, number));
                if !entered {
                    sink.push(
                        "E2",
                        &path,
                        place,
                        format!("the mark `{id}` has no entry in QUESTIONS.md"),
                        "every `PROPOSED-n` and `QUESTION-n` has entry n in QUESTIONS.md with what is missing and, for a proposal, what you chose and an alternative",
                    );
                }
                sink.mark(ModelMark { mark: id, file: path, line: place.0, text });
            }
        }
    }
    required(krate, index, sink);
}

/// The IDs that start a `//` comment and end with `:`, and the text after them.
fn comment_mark(line: &str) -> Option<(Vec<String>, String)> {
    let comment = line.trim_start().strip_prefix("//")?;
    if comment.starts_with('/') || comment.starts_with('!') {
        return None;
    }
    let (head, text) = comment.split_once(':')?;
    let ids: Vec<String> = head.split(',').map(|id| id.trim().to_string()).collect();
    let all_marks = ids.iter().all(|id| kind_of(id).is_some() || looks_like_an_id(id));
    (all_marks && !ids.is_empty()).then(|| (ids, text.trim().to_string()))
}

/// `R-ord-2` or `PROPOSED-x`: meant as an ID, so E1 reports it instead of ignoring it.
fn looks_like_an_id(word: &str) -> bool {
    (word.starts_with("R-") || word.starts_with("PROPOSED-") || word.starts_with("QUESTION-")) && !word.contains(' ')
}

/// Entry `n`: the mark itself, a heading `## n` or a list item `n.` in QUESTIONS.md.
fn has_entry(text: &str, mark: &str, number: &str) -> bool {
    text.contains(mark)
        || text.lines().any(|line| {
            let line = line.trim_start().trim_start_matches('#').trim_start();
            line.strip_prefix(number).is_some_and(|rest| rest.starts_with(['.', ')', ' ', ':']))
        })
}

struct RuleAttrs {
    found: Vec<((usize, usize), String, String)>,
}

impl RuleAttrs {
    fn add(&mut self, attrs: &[syn::Attribute], what: String) {
        for (id, place) in rule_ids(attrs).unwrap_or_default() {
            self.found.push((place, id, what.clone()));
        }
    }
}

impl<'a> Visit<'a> for RuleAttrs {
    fn visit_item_fn(&mut self, item: &'a syn::ItemFn) {
        self.add(&item.attrs, format!("fn {}", item.sig.ident));
        syn::visit::visit_item_fn(self, item);
    }

    fn visit_impl_item_fn(&mut self, item: &'a syn::ImplItemFn) {
        self.add(&item.attrs, format!("fn {}", item.sig.ident));
        syn::visit::visit_impl_item_fn(self, item);
    }

    fn visit_item_const(&mut self, item: &'a syn::ItemConst) {
        self.add(&item.attrs, format!("const {}", item.ident));
        syn::visit::visit_item_const(self, item);
    }
}

/// `.because("..")` calls, with the arm or function they are in as the text for the
/// reviewer's list.
#[derive(Default)]
struct BecauseCalls {
    found: Vec<((usize, usize), String, String)>,
    not_literal: Vec<(usize, usize)>,
    /// Where the visitor is: the function, then the pattern of the arm.
    context: Vec<String>,
}

impl<'a> Visit<'a> for BecauseCalls {
    fn visit_item_fn(&mut self, item: &'a syn::ItemFn) {
        self.context.push(format!("fn {}", item.sig.ident));
        syn::visit::visit_item_fn(self, item);
        self.context.pop();
    }

    fn visit_impl_item_fn(&mut self, item: &'a syn::ImplItemFn) {
        self.context.push(format!("fn {}", item.sig.ident));
        syn::visit::visit_impl_item_fn(self, item);
        self.context.pop();
    }

    fn visit_arm(&mut self, arm: &'a syn::Arm) {
        self.context.push(format!("arm {}", compact(&arm.pat)));
        syn::visit::visit_arm(self, arm);
        self.context.pop();
    }

    fn visit_expr_method_call(&mut self, call: &'a syn::ExprMethodCall) {
        if call.method == "because" && call.args.len() == 1 {
            let literal = match peel_expr(&call.args[0]) {
                Expr::Lit(lit) => match &lit.lit {
                    Lit::Str(text) => Some(text),
                    _ => None,
                },
                _ => None,
            };
            match literal {
                Some(text) => {
                    let what = self.context.last().cloned().unwrap_or_default();
                    self.found.push((place_of(text), text.value(), what));
                }
                None => self.not_literal.push(place_of(&call.args[0])),
            }
        }
        syn::visit::visit_expr_method_call(self, call);
    }
}

/// E4: `#[rule]` on decisions, public constructors of domain types and public free
/// functions (calculations, queries, contracts).
fn required(krate: &Crate, index: &KernelIndex, sink: &mut Sink) {
    let help = "name the rules this element implements with `#[rule(\"R-...\")]`; if no rule covers it, write an entry in QUESTIONS.md and mark it `PROPOSED-n` or `QUESTION-n`";
    for block in index.impls_of("Lifecycle") {
        let file = sink.file_of(block.module);
        for method in methods(&block.item) {
            let name = method.sig.ident.to_string();
            if (name == "decide" || name == "decide_new") && rule_ids(&method.attrs).is_none() {
                sink.push("E4", &file, place_of(&method.sig.ident), format!("`{name}` has no rule mark"), help);
            }
        }
    }
    for ty in (0..index.types.len()).filter(|&t| index.is_domain(t)) {
        for constructor in index.constructors(ty) {
            if matches!(constructor.vis, Visibility::Public(_)) && rule_ids(&constructor.attrs).is_none() {
                let module = index
                    .inherent()
                    .find(|b| b.self_type == Some(ty))
                    .map(|b| b.module)
                    .unwrap_or(index.types[ty].module);
                sink.push(
                    "E4",
                    &sink.file_of(module),
                    place_of(&constructor.sig.ident),
                    format!("the constructor `{}::{}` has no rule mark", index.types[ty].name, constructor.sig.ident),
                    help,
                );
            }
        }
    }
    for (module, m) in krate.modules.iter().enumerate().filter(|(_, m)| !m.test) {
        for item in &m.items {
            if let Item::Fn(function) = item
                && matches!(function.vis, Visibility::Public(_))
                && !has_receiver(&function.sig)
                && rule_ids(&function.attrs).is_none()
            {
                sink.push(
                    "E4",
                    &sink.file_of(module),
                    place_of(&function.sig.ident),
                    format!("the public function `{}` has no rule mark", function.sig.ident),
                    help,
                );
            }
        }
    }
}
