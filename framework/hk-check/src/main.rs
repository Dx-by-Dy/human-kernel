//! `hk-check [--requirements PATH] [--questions PATH] [WORKSPACE]`
//!
//! Errors go to stderr, the list of model marks to stdout. The exit code is 1 if there
//! is any error, 2 if the workspace cannot be read.

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let mut root = None;
    let mut requirements = None;
    let mut questions = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--requirements" => requirements = args.next().map(PathBuf::from),
            "--questions" => questions = args.next().map(PathBuf::from),
            "--help" | "-h" => {
                println!("usage: hk-check [--requirements PATH] [--questions PATH] [WORKSPACE]");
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
    match hk_check::check(&config) {
        Ok(report) => {
            eprint!("{}", report.render_errors(&config.root));
            print!("{}", report.render_marks(&config.root));
            if report.findings.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
        }
        Err(error) => {
            eprintln!("hk-check: {}", error.0);
            ExitCode::from(2)
        }
    }
}
