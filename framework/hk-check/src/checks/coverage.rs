//! The rule coverage (D63, step 3): for each rule of the requirements, how many
//! elements of the kernel name it in a mark and how many scenarios name it. A scenario
//! names a rule by its name (`r_ord_3_only_the_customer_cancels`), by `#[rule(..)]`, or
//! by the label of an invariant (`sim.invariant("R-ORD-5: ...", ..)`).
//!
//! A rule without an element or without a scenario is a warning, not an error: a rule
//! may be kept by the shell, and the scenarios may still be written. A scenario that
//! names a rule missing from the requirements is E1, as a mark is.

use syn::visit::Visit;

use super::Sink;
use super::marks::{Sources, is_rule_id, rule_ids_in};
use crate::report::{Cited, Coverage, Report};
use crate::source::Crate;
use crate::syntax::{has_attr, place_of, rule_ids};

/// Scenarios of a kernel: its test code.
pub fn scenarios(krate: &Crate, sources: &Sources, sink: &mut Sink) {
    for (module, m) in krate.modules.iter().enumerate().filter(|(_, m)| m.test) {
        let file = sink.file_of(module);
        let mut visitor = Scenarios { found: Vec::new() };
        for item in &m.items {
            visitor.visit_item(item);
        }
        for (rule, place, text) in visitor.found {
            if let Some(rules) = &sources.rules
                && !rules.contains(&rule)
            {
                sink.push(
                    "E1",
                    &file,
                    place,
                    format!("the scenario `{text}` names `{rule}`, which is not in the requirements"),
                    "name a scenario after a rule of the requirements: `r_ord_2_...` covers `R-ORD-2`",
                );
            }
            sink.scenario(Cited { rule, file: file.clone(), line: place.0, text });
        }
    }
}

/// Rule IDs at the start of a test name: `r_acc_2_r_acc_3_...` names `R-ACC-2` and
/// `R-ACC-3`.
pub fn rules_in_name(name: &str) -> Vec<String> {
    let words: Vec<&str> = name.split('_').collect();
    let mut found = Vec::new();
    let mut rest = words.as_slice();
    while let [first, area, number, tail @ ..] = rest {
        let area_ok = !area.is_empty() && area.chars().all(|c| c.is_ascii_lowercase());
        let number_ok = !number.is_empty() && number.chars().all(|c| c.is_ascii_digit());
        if *first != "r" || !area_ok || !number_ok {
            break;
        }
        found.push(format!("R-{}-{number}", area.to_ascii_uppercase()));
        rest = tail;
    }
    found
}

struct Scenarios {
    found: Vec<(String, (usize, usize), String)>,
}

impl Scenarios {
    fn test(&mut self, attrs: &[syn::Attribute], ident: &syn::Ident) {
        if !attrs.iter().any(|a| a.path().segments.last().is_some_and(|s| s.ident == "test")) {
            return;
        }
        let name = ident.to_string();
        for rule in rules_in_name(&name) {
            self.found.push((rule, place_of(ident), name.clone()));
        }
        if has_attr(attrs, "rule") {
            for (rule, place) in rule_ids(attrs).unwrap_or_default() {
                if is_rule_id(&rule) {
                    self.found.push((rule, place, name.clone()));
                }
            }
        }
    }
}

impl<'ast> Visit<'ast> for Scenarios {
    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        self.test(&item.attrs, &item.sig.ident);
        syn::visit::visit_item_fn(self, item);
    }

    fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
        self.test(&item.attrs, &item.sig.ident);
        syn::visit::visit_impl_item_fn(self, item);
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        if call.method == "invariant"
            && let Some(syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(label), .. })) = call.args.first()
        {
            let text = label.value();
            let head = text.split(':').next().unwrap_or_default();
            for rule in rule_ids_in(head) {
                self.found.push((rule, place_of(label), format!("invariant {text:?}")));
            }
        }
        syn::visit::visit_expr_method_call(self, call);
    }
}

/// Rules defined in the requirements: an ID that starts a list item (`- **R-ORD-2.**`,
/// `- R-ORD-2: ...`), with the `##` section it is in. If no line defines a rule this
/// way, every ID the text names counts, in its own section.
pub fn defined(text: &str) -> Vec<(String, String)> {
    let mut section = String::new();
    let mut found: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        if let Some(heading) = line.strip_prefix("## ") {
            section = heading.trim().to_string();
            continue;
        }
        let item = line.trim_start();
        let Some(item) = item.strip_prefix("- ").or_else(|| item.strip_prefix("* ")) else { continue };
        let item = item.trim_start().trim_start_matches('*').trim_start_matches('`');
        let id: String = item.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
        if is_rule_id(&id) && !found.iter().any(|(known, _)| *known == id) {
            found.push((id, section.clone()));
        }
    }
    if found.is_empty() {
        found = rule_ids_in(text).into_iter().map(|id| (id, String::new())).collect();
    }
    found
}

/// Fills `report.coverage` with the rules in scope and warns about the uncovered ones.
/// `sections`: parts of `##` headings; empty means every rule.
pub fn report(requirements: &str, sections: &[String], report: &mut Report) {
    for (rule, section) in defined(requirements) {
        if !sections.is_empty() && !sections.iter().any(|s| section.contains(s.as_str())) {
            continue;
        }
        let elements = report.elements.iter().filter(|c| c.rule == rule).count();
        let scenarios = report.scenarios.iter().filter(|c| c.rule == rule).count();
        if elements == 0 {
            report
                .warnings
                .push(format!("rule coverage: no element of the kernel names `{rule}` (`#[rule]` or `.because`)"));
        }
        if scenarios == 0 {
            let name = rule.to_ascii_lowercase().replace('-', "_");
            report.warnings.push(format!("rule coverage: no scenario names `{rule}`: name one after it, `{name}_...`"));
        }
        report.coverage.push(Coverage { rule, elements, scenarios });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_name_names_the_rules_it_starts_with() {
        assert_eq!(rules_in_name("r_acc_2_an_email_is_taken"), ["R-ACC-2"]);
        assert_eq!(rules_in_name("r_acc_2_r_chat_10_both"), ["R-ACC-2", "R-CHAT-10"]);
        assert!(rules_in_name("rejects_twice").is_empty());
        assert!(rules_in_name("r_2_acc").is_empty());
    }

    #[test]
    fn rules_are_defined_by_list_items_under_sections() {
        let text = "# T\n- Rules look like `R-ORD-9`.\n## Stage 1\n- **R-ORD-1.** One (R-ORD-2).\n- R-ORD-2: Two.\n## Stage 2\n- **R-PAY-1.** Three.\n";
        let found = defined(text);
        let expected = [("R-ORD-1", "Stage 1"), ("R-ORD-2", "Stage 1"), ("R-PAY-1", "Stage 2")];
        assert_eq!(found, expected.map(|(a, b)| (a.to_string(), b.to_string())));
    }
}
