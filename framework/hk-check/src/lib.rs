//! `hk-check`: what the compiler cannot check about a kernel and its shell (D35, D61).
//!
//! It reads the code with `syn`, without types. A kernel is a crate of the workspace
//! that uses `hk-core` under the name `hk`; every other crate except the framework is
//! a shell. The checks are grouped in the modules of [`checks`]; each module says what
//! its checks look at.

#![forbid(unsafe_code)]

pub mod checks;
pub mod kernel;
pub mod names;
pub mod report;
pub mod source;
pub mod syntax;

use std::path::PathBuf;

use checks::Sink;
use checks::marks::{Sources, rule_ids_in};
use checks::shell::Kernels;
use kernel::KernelIndex;
pub use report::{Finding, ModelMark, Report};
use source::{LoadError, Role};

pub struct Config {
    /// The directory reports show paths from.
    pub root: PathBuf,
    /// Crate directories to check.
    pub crates: Vec<PathBuf>,
    /// The requirements with the rule IDs; rule IDs are not checked without it.
    pub requirements: Option<PathBuf>,
    /// The questions with entries for `PROPOSED-n` and `QUESTION-n`.
    pub questions: Option<PathBuf>,
    /// Parts of `##` headings of the requirements whose rules the coverage covers
    /// (`Stage 1`); empty means every rule.
    pub sections: Vec<String>,
}

impl Config {
    /// The workspace at `root`, with `REQUIREMENTS.md` and `QUESTIONS.md` next to it.
    pub fn workspace(root: PathBuf) -> Result<Config, LoadError> {
        let crates = source::members(&root)?;
        Ok(Config {
            requirements: Some(root.join("REQUIREMENTS.md")),
            questions: Some(root.join("QUESTIONS.md")),
            sections: Vec::new(),
            root,
            crates,
        })
    }
}

pub fn check(config: &Config) -> Result<Report, LoadError> {
    let mut report = Report::default();
    let mut crates = Vec::new();
    for dir in &config.crates {
        if let Some(krate) = source::load_crate(dir)? {
            crates.push(krate);
        }
    }
    let requirements = config.requirements.as_ref().and_then(|path| std::fs::read_to_string(path).ok());
    let rules = requirements.as_deref().map(rule_ids_in);
    if rules.is_none() {
        report.warnings.push("no requirements file found: rule IDs are not checked against the requirements".into());
    }
    let questions = config.questions.as_ref().and_then(|path| std::fs::read_to_string(path).ok());
    let sources = Sources { rules, questions };
    let indexes: Vec<Option<KernelIndex>> =
        crates.iter().map(|k| (k.role == Role::Kernel).then(|| KernelIndex::build(k))).collect();
    for (krate, index) in crates.iter().zip(&indexes) {
        if let Some(index) = index {
            let mut sink = Sink::new(krate, &mut report);
            checks::form::check(index, &mut sink);
            checks::types::check(index, &mut sink);
            checks::setup::check(krate, index, &mut sink);
            checks::marks::check(krate, index, &sources, &mut sink);
            checks::coverage::scenarios(krate, &sources, &mut sink);
        }
    }
    let kernels = Kernels {
        list: crates
            .iter()
            .zip(&indexes)
            .filter_map(|(krate, index)| index.as_ref().map(|index| (krate, index)))
            .collect(),
    };
    for krate in crates.iter().filter(|k| k.role == Role::Shell) {
        let mut sink = Sink::new(krate, &mut report);
        checks::shell::check(krate, &kernels, &mut sink);
        checks::flow::check(krate, &kernels, &mut sink);
    }
    if let Some(text) = &requirements {
        checks::coverage::report(text, &config.sections, &mut report);
    }
    report.sort();
    Ok(report)
}
