//! `hk-check [--requirements PATH] [--questions PATH] [--section TEXT].. [WORKSPACE]`
//!
//! Errors and warnings go to stderr; the list of model marks, the wiring list and the
//! rule coverage to stdout. `--section` limits the coverage to the rules under `##`
//! headings of the requirements that contain the text; it can be given several times.
//! The exit code is 1 if there is any error, 2 if the workspace cannot be read.

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let mut root = None;
    let mut requirements = None;
    let mut questions = None;
    let mut sections = Vec::new();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--requirements" => requirements = args.next().map(PathBuf::from),
            "--questions" => questions = args.next().map(PathBuf::from),
            "--section" => sections.extend(args.next()),
            "--help" | "-h" => {
                println!("usage: hk-check [--requirements PATH] [--questions PATH] [--section TEXT].. [WORKSPACE]");
                return ExitCode::SUCCESS;
            }
            _ => root = Some(PathBuf::from(arg)),
        }
    }
    let root = root.unwrap_or_else(|| PathBuf::from("."));
    let mut config = match hk_check::Config::workspace(root) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("hk-check: {}", error.0);
            return ExitCode::from(2);
        }
    };
    if requirements.is_some() {
        config.requirements = requirements;
    }
    if questions.is_some() {
        config.questions = questions;
    }
    config.sections = sections;
    match hk_check::check(&config) {
        Ok(report) => {
            eprint!("{}", report.render_errors(&config.root));
            print!("{}", report.render_marks(&config.root));
            print!("{}", report.render_wiring(&config.root));
            print!("{}", report.render_coverage());
            if report.findings.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
        }
        Err(error) => {
            eprintln!("hk-check: {}", error.0);
            ExitCode::from(2)
        }
    }
}
