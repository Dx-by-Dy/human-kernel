//! Findings and how they are printed: like `rustc`, so an agent reads them as it
//! reads compiler errors. Each one names the check, says what is wrong in the terms of
//! the framework and what to do instead.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    /// `A1`, `D3`: the check in the catalogue.
    pub check: &'static str,
    pub file: PathBuf,
    pub line: usize,
    pub column: usize,
    pub message: String,
    pub help: &'static str,
}

/// A `PROPOSED-n` or `QUESTION-n` mark, for the reviewer's list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelMark {
    pub mark: String,
    pub file: PathBuf,
    pub line: usize,
    pub text: String,
}

#[derive(Default)]
pub struct Report {
    pub findings: Vec<Finding>,
    pub marks: Vec<ModelMark>,
    pub warnings: Vec<String>,
}

impl Report {
    pub fn sort(&mut self) {
        self.findings.sort_by(|a, b| (&a.file, a.line, a.column, a.check).cmp(&(&b.file, b.line, b.column, b.check)));
        self.findings.dedup();
        self.marks.sort_by(|a, b| (&a.file, a.line, &a.mark).cmp(&(&b.file, b.line, &b.mark)));
    }

    /// Errors and warnings, for stderr. Paths are shown relative to `root`.
    pub fn render_errors(&self, root: &Path) -> String {
        let mut out = String::new();
        for warning in &self.warnings {
            let _ = writeln!(out, "warning: {warning}\n");
        }
        for finding in &self.findings {
            let shown = finding.file.strip_prefix(root).unwrap_or(&finding.file);
            let source = std::fs::read_to_string(&finding.file).unwrap_or_default();
            let code = source.lines().nth(finding.line.saturating_sub(1)).unwrap_or_default();
            let gutter = finding.line.to_string().len();
            let pad = " ".repeat(gutter);
            let _ = writeln!(out, "error[hk::{}]: {}", finding.check, finding.message);
            let _ = writeln!(out, "{pad}--> {}:{}:{}", shown.display(), finding.line, finding.column);
            let _ = writeln!(out, "{pad} |");
            let _ = writeln!(out, "{} | {code}", finding.line);
            let marker = " ".repeat(finding.column.saturating_sub(1));
            let _ = writeln!(out, "{pad} | {marker}^");
            let _ = writeln!(out, "{pad} = help: {}\n", finding.help);
        }
        match self.findings.len() {
            0 => out.push_str("hk-check: no errors\n"),
            1 => out.push_str("hk-check: 1 error\n"),
            n => {
                let _ = writeln!(out, "hk-check: {n} errors");
            }
        }
        out
    }

    /// The list of model marks, for stdout.
    pub fn render_marks(&self, root: &Path) -> String {
        if self.marks.is_empty() {
            return "Marks of the model: none\n".to_string();
        }
        let mut out = String::from("Marks of the model:\n");
        for mark in &self.marks {
            let shown = mark.file.strip_prefix(root).unwrap_or(&mark.file);
            let _ = writeln!(out, "  {:<12} {}:{}  {}", mark.mark, shown.display(), mark.line, mark.text);
        }
        out
    }
}
