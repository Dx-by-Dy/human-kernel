//! The example of the framework (`framework/example`, the one the README follows)
//! passes the tool: no errors, no warnings, every rule with an element and a scenario.

use std::path::Path;

use hk_check::{Config, check};

#[test]
fn the_example_passes() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../example");
    let mut config = Config::workspace(root.clone()).unwrap();
    config.questions = None;
    let report = check(&config).unwrap();
    assert!(report.findings.is_empty(), "{}", report.render_errors(&root));
    assert_eq!(report.warnings, Vec::<String>::new());
    assert!(report.marks.is_empty());
    assert!(report.coverage.iter().all(|c| c.elements > 0 && c.scenarios > 0), "{}", report.render_coverage());
    let wiring = report.render_wiring(&root);
    assert!(wiring.contains("shell/src/lib.rs:34  executor \"ship\" for Shipment: runs fn ship"), "{wiring}");
}
