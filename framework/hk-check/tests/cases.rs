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

/// The kernel of sketch 02 (the example, stage 1 so far) is a slice: stand-ins of
/// machines outside it keep `#[allow(dead_code)]`, and a few elements still lack rule
/// marks. This is the list the example has to fix (TODO.md).
#[test]
fn the_kernel_of_sketch_02() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let sketch = repo.join("sketches/02-facts-and-queries");
    let config = Config {
        root: sketch.clone(),
        crates: vec![sketch.clone()],
        requirements: Some(repo.join("examples/prospera/REQUIREMENTS.md")),
        questions: Some(repo.join("examples/prospera/DECISIONS.md")),
    };
    let report = check(&config).unwrap();
    let mut found: Vec<String> = report
        .findings
        .iter()
        .map(|f| format!("{} {}:{}", f.check, f.file.strip_prefix(&sketch).unwrap().display(), f.line))
        .collect();
    found.sort();
    let expected = [
        "B4 kernel/data/account.rs:95",
        "B6 kernel/data/account.rs:61",
        "B6 kernel/data/account.rs:85",
        "B6 kernel/data/notices.rs:10",
        "B6 kernel/data/notices.rs:20",
        "B6 kernel/data/notices.rs:38",
        "B6 kernel/data/notices.rs:47",
        "B6 kernel/data/payment.rs:78",
        "E4 kernel/data/account.rs:67",
        "E4 kernel/data/payment.rs:18",
        "E4 kernel/data/text.rs:66",
        "E4 kernel/machines/subscription.rs:49",
        "E4 kernel/machines/subscription.rs:55",
    ];
    assert_eq!(found, expected, "{}", report.render_errors(&sketch));
    let marks: Vec<&str> = report.marks.iter().map(|m| m.mark.as_str()).collect();
    assert_eq!(marks, ["QUESTION-4", "QUESTION-4"]);
}
