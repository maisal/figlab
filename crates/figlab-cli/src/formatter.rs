//! The CLI owns file access. All formatting decisions live in figlab-lang.

use crate::{files, startup_error};
use figlab_lang::{format, parser::FileKind};
use figlab_runner::error_summary;
use std::{path::Path, process::ExitCode};

pub(super) fn run(path: &Path, check: bool) -> ExitCode {
    let name = path.display();
    let kind = match path.extension().and_then(|ext| ext.to_str()) {
        Some("figc") => FileKind::Command,
        Some("figf") => FileKind::Function,
        _ => {
            eprintln!("expected a .figc or .figf file, got '{name}'");
            return ExitCode::from(2);
        }
    };
    let failure = |error: std::io::Error| {
        let message = match error.get_ref() {
            Some(reason) => startup_error(path, reason),
            None => startup_error(path, error.kind()),
        };
        eprintln!("{name}:{message}");
        ExitCode::FAILURE
    };
    let source = match files::read_source(path) {
        Ok(source) => source,
        Err(error) => return failure(error),
    };
    let formatted = match format(kind, &source.bytes) {
        Ok(text) => text,
        Err(errors) => {
            for error in errors {
                let at = error.at;
                let code = error.code;
                eprintln!(
                    "{name}:{}:{}: {code}: {}",
                    at.line,
                    at.column,
                    error_summary(code)
                );
            }
            return ExitCode::FAILURE;
        }
    };
    if source.bytes == formatted.as_bytes() {
        return ExitCode::SUCCESS;
    }
    if check {
        eprintln!("{name} needs formatting");
        return ExitCode::FAILURE;
    }
    match files::replace_file(path, formatted.as_bytes(), Some(&source)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => failure(error),
    }
}
