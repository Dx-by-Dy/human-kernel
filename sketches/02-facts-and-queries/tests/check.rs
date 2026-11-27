//! `hk-check` on this sketch. The kernel is a slice of stage 1: stand-ins of machines
//! outside it keep `#[allow(dead_code)]`, and a few elements still lack rule marks.
//! This is the list the example has to fix (TODO.md). The test lives here, not in the
//! framework, so that the framework never refers to the example (D46, D63).

use std::path::Path;

use hk_check::{Config, check};

#[test]
fn hk_check_reports_the_known_list() {
    let sketch = Path::new(env!("CARGO_MANIFEST_DIR"));
    let repo = sketch.join("../..");
    let config = Config {
        root: sketch.to_path_buf(),
        crates: vec![sketch.to_path_buf()],
        requirements: Some(repo.join("examples/prospera/REQUIREMENTS.md")),
        questions: Some(repo.join("examples/prospera/DECISIONS.md")),
        sections: Vec::new(),
    };
    let report = check(&config).unwrap();
    let mut found: Vec<String> = report
        .findings
        .iter()
        .map(|f| format!("{} {}:{}", f.check, f.file.strip_prefix(sketch).unwrap().display(), f.line))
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
    assert_eq!(found, expected, "{}", report.render_errors(sketch));
    let marks: Vec<&str> = report.marks.iter().map(|m| m.mark.as_str()).collect();
    assert_eq!(marks, ["QUESTION-4", "QUESTION-4"]);
}
