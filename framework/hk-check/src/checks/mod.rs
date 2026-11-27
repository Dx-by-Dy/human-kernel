//! The checks, by group: A — the form of decisions, B — kernel types, D — the shell,
//! E — rule marks. C (facts and columns) is checked at run time instead (D61, item 3).
//! Besides the errors, the tool builds the wiring list and the rule coverage (D64).

pub mod coverage;
pub mod flow;
pub mod form;
pub mod marks;
pub mod setup;
pub mod shell;
pub mod types;

use std::path::{Path, PathBuf};

use syn::Item;

use crate::report::{Cited, Finding, ModelMark, Report, Wire};
use crate::source::Crate;

/// Where the checks of one crate put what they find.
pub struct Sink<'a> {
    krate: &'a Crate,
    report: &'a mut Report,
}

impl<'a> Sink<'a> {
    pub fn new(krate: &'a Crate, report: &'a mut Report) -> Self {
        Sink { krate, report }
    }

    pub fn file_of(&self, module: usize) -> PathBuf {
        self.krate.module_file(module).path.clone()
    }

    /// The items of every non-test module, with the module's index.
    pub fn kernel_code(&self) -> Vec<(usize, &'a [Item])> {
        let krate: &'a Crate = self.krate;
        krate.modules.iter().enumerate().filter(|(_, m)| !m.test).map(|(i, m)| (i, m.items.as_slice())).collect()
    }

    pub fn push(
        &mut self,
        check: &'static str,
        file: &Path,
        place: (usize, usize),
        message: String,
        help: &'static str,
    ) {
        self.report.findings.push(Finding {
            check,
            file: file.to_path_buf(),
            line: place.0,
            column: place.1,
            message,
            help,
        });
    }

    pub fn mark(&mut self, mark: ModelMark) {
        self.report.marks.push(mark);
    }

    /// A rule ID in a mark of the kernel code.
    pub fn element(&mut self, cited: Cited) {
        self.report.elements.push(cited);
    }

    /// A rule ID in the name of a scenario or the label of an invariant.
    pub fn scenario(&mut self, cited: Cited) {
        self.report.scenarios.push(cited);
    }

    pub fn wire(&mut self, wire: Wire) {
        self.report.wiring.push(wire);
    }
}

/// The line of a key in a manifest, for findings about dependencies.
pub fn manifest_place(text: &str, key: &str) -> (usize, usize) {
    text.lines()
        .position(|line| {
            let line = line.trim_start();
            line.strip_prefix(key).is_some_and(|rest| rest.trim_start().starts_with(['=', '.']))
        })
        .map(|line| (line + 1, 1))
        .unwrap_or((1, 1))
}
