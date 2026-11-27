//! Each directory in `tests/cases/` is a small workspace on a neutral domain (orders):
//! a kernel and a shell. A line that must be reported ends with `//~ hk::A1` (several
//! checks: `//~ hk::A1 hk::A4`); in a manifest the mark is `#~ hk::B6`. The test runs
//! the tool on the workspace and compares what it reports with the marks, both ways.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use hk_check::{Config, check};

type Expected = BTreeSet<(PathBuf, usize, String)>;

fn cases_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cases")
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs" || e == "toml") {
            out.push(path);
        }
    }
}

fn expected(root: &Path) -> Expected {
    let mut all = Vec::new();
    files(root, &mut all);
    let mut marks = Expected::new();
    for path in all {
        let text = fs::read_to_string(&path).unwrap();
        let marker = if path.extension().is_some_and(|e| e == "toml") { "#~" } else { "//~" };
        for (number, line) in text.lines().enumerate() {
            let Some((_, list)) = line.split_once(marker) else { continue };
            for check in list.split_whitespace() {
                let check = check.strip_prefix("hk::").unwrap_or(check);
                marks.insert((path.strip_prefix(root).unwrap().to_path_buf(), number + 1, check.to_string()));
            }
        }
    }
    marks
}

fn run(name: &str) -> hk_check::Report {
    let root = cases_dir().join(name);
    let config = Config::workspace(root).unwrap();
    check(&config).unwrap()
}

fn compare(name: &str) {
    let root = cases_dir().join(name);
    let report = run(name);
    let found: Expected = report
        .findings
        .iter()
        .map(|f| (f.file.strip_prefix(&root).unwrap().to_path_buf(), f.line, f.check.to_string()))
        .collect();
    let wanted = expected(&root);
    let missed: Vec<_> = wanted.difference(&found).collect();
    let extra: Vec<_> = found.difference(&wanted).collect();
    if !missed.is_empty() || !extra.is_empty() {
        eprintln!("{}", report.render_errors(&root));
        panic!("case `{name}`:\n  not reported: {missed:#?}\n  not expected: {extra:#?}");
    }
}

#[test]
fn a_kernel_and_a_shell_that_follow_the_rules_pass() {
    compare("clean");
    let report = run("clean");
    let marks: Vec<&str> = report.marks.iter().map(|m| m.mark.as_str()).collect();
    assert_eq!(marks, ["PROPOSED-1", "PROPOSED-1"]);
    assert_eq!(report.warnings, Vec::<String>::new());
    assert!(report.coverage.iter().all(|c| c.elements > 0 && c.scenarios > 0));
    let root = cases_dir().join("clean");
    assert_eq!(
        report.render_wiring(&root),
        "Wiring:\n  shell/src/main.rs:14  fn place: builds OrderEvent::Place -> Order; sends to Order\n"
    );
}

#[test]
fn the_form_of_decisions_and_applications() {
    compare("form");
}

#[test]
fn kernel_types() {
    compare("types");
}

#[test]
fn the_setup_of_a_kernel_crate() {
    compare("setup");
}

#[test]
fn the_shell() {
    compare("shell");
}

#[test]
fn rule_marks() {
    compare("marks");
    let report = run("marks");
    let marks: Vec<&str> = report.marks.iter().map(|m| m.mark.as_str()).collect();
    assert_eq!(marks, ["QUESTION-1", "PROPOSED-7"]);
}

#[test]
fn without_requirements_rule_ids_are_not_checked_and_a_warning_says_so() {
    let report = run("form");
    assert_eq!(report.warnings.len(), 1);
    assert!(report.warnings[0].contains("requirements"));
}

#[test]
fn what_the_shell_does_with_kernel_objects() {
    compare("flow");
}

#[test]
fn the_wiring_list_shows_what_builds_which_events() {
    let root = cases_dir().join("flow");
    let report = run("flow");
    let shown = report.render_wiring(&root);
    for line in [
        "shell/src/choice.rs:22  fn send_each: builds OrderEvent::Upgrade -> Order, OrderEvent::Downgrade -> Order; sends to Order",
        "shell/src/main.rs:10  machine Order as \"order\"",
        "shell/src/main.rs:11  executor \"ship\" for Shipment: runs fn release::ship",
        "shell/src/main.rs:12  executor \"notify\" for Notice: builds OrderEvent::Downgrade -> Order; sends to Order",
    ] {
        assert!(shown.contains(line), "no line `{line}` in:\n{shown}");
    }
}

#[test]
fn the_coverage_counts_elements_and_scenarios_of_the_rules_in_scope() {
    let mut config = Config::workspace(cases_dir().join("flow")).unwrap();
    config.sections = vec!["Stage 1".into()];
    let report = check(&config).unwrap();
    let coverage: Vec<(&str, usize, usize)> =
        report.coverage.iter().map(|c| (c.rule.as_str(), c.elements, c.scenarios)).collect();
    assert_eq!(coverage, [("R-ORD-1", 3, 1), ("R-ORD-2", 1, 1), ("R-ORD-3", 1, 1), ("R-ORD-4", 0, 0)]);
    let warnings: Vec<&str> = report.warnings.iter().map(String::as_str).collect();
    assert_eq!(
        warnings,
        [
            "rule coverage: no element of the kernel names `R-ORD-4` (`#[rule]` or `.because`)",
            "rule coverage: no scenario names `R-ORD-4`: name one after it, `r_ord_4_...`",
        ]
    );
}
