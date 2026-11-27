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

/// One line of the wiring list (D64, item 2): a function of the shell and the kernel
/// events it builds, an executor and the command data it runs on, or a machine the
/// shell registers with the driver.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wire {
    pub file: PathBuf,
    pub line: usize,
    /// `fn place`, `executor "ship" for ShipRequest`, `machine Order as "order"`.
    pub what: String,
    /// `OrderEvent::Place -> Order`: each event with the machine it is for.
    pub events: Vec<String>,
    /// Machines named in `send::<M>`, `send_named::<M>`, `Reply::to::<M>`.
    pub sends: Vec<String>,
    /// The function an executor runs, if it is not a closure.
    pub runs: Option<String>,
}

/// A place that names a rule: an element of the kernel or a scenario.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cited {
    pub rule: String,
    pub file: PathBuf,
    pub line: usize,
    pub text: String,
}

/// What covers one rule of the requirements.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Coverage {
    pub rule: String,
    pub elements: usize,
    pub scenarios: usize,
}

#[derive(Default)]
pub struct Report {
    pub findings: Vec<Finding>,
    pub marks: Vec<ModelMark>,
    pub warnings: Vec<String>,
    pub wiring: Vec<Wire>,
    /// Rule IDs in marks of the kernel code.
    pub elements: Vec<Cited>,
    /// Rule IDs in names of scenarios and in labels of invariants.
    pub scenarios: Vec<Cited>,
    /// Rules of the requirements in scope, in their order; empty without requirements.
    pub coverage: Vec<Coverage>,
}

impl Report {
    pub fn sort(&mut self) {
        self.findings.sort_by(|a, b| (&a.file, a.line, a.column, a.check).cmp(&(&b.file, b.line, b.column, b.check)));
        self.findings.dedup();
        self.marks.sort_by(|a, b| (&a.file, a.line, &a.mark).cmp(&(&b.file, b.line, &b.mark)));
        self.wiring.sort_by(|a, b| (&a.file, a.line).cmp(&(&b.file, b.line)));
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

    /// The wiring list, for stdout.
    pub fn render_wiring(&self, root: &Path) -> String {
        if self.wiring.is_empty() {
            return "Wiring: none\n".to_string();
        }
        let mut out = String::from("Wiring:\n");
        for wire in &self.wiring {
            let shown = wire.file.strip_prefix(root).unwrap_or(&wire.file);
            let mut parts = Vec::new();
            if let Some(runs) = &wire.runs {
                parts.push(format!("runs {runs}"));
            }
            if !wire.events.is_empty() {
                parts.push(format!("builds {}", wire.events.join(", ")));
            }
            if !wire.sends.is_empty() {
                parts.push(format!("sends to {}", wire.sends.join(", ")));
            }
            let rest = if parts.is_empty() { String::new() } else { format!(": {}", parts.join("; ")) };
            let _ = writeln!(out, "  {}:{}  {}{rest}", shown.display(), wire.line, wire.what);
        }
        out
    }

    /// The rule coverage, for stdout.
    pub fn render_coverage(&self) -> String {
        if self.coverage.is_empty() {
            return String::new();
        }
        let width = self.coverage.iter().map(|c| c.rule.len()).max().unwrap_or_default();
        let mut out = String::from("Rule coverage (elements, scenarios):\n");
        for rule in &self.coverage {
            let _ = writeln!(out, "  {:<width$}  {:>3}  {:>3}", rule.rule, rule.elements, rule.scenarios);
        }
        out
    }
}
