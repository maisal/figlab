//! Static checking uses the language worker's diagnostics. Only the CLI
//! resolves the script path and the optional project on disk.

use crate::{file_kind, open_project, startup_error};
use figlab_graph::Model;
use figlab_lang::{
    checker::semantic::Project,
    help::{Catalog, Page},
    parser::{FileKind, Parsed, StatementKind, parse},
    service::diagnostics,
};
use figlab_runner::Session;
use std::{fs, path::Path, process::ExitCode};

fn snapshot(session: Session, graphs: Model) -> Project {
    let mut project = Project::from(&session.store().index());
    project.set_functions(session.help());
    project.sources = Some(session.sources().map(str::to_owned).collect());
    project.graphs = Some(
        graphs
            .graphs()
            .iter()
            .map(|graph| {
                let names = graph
                    .traces()
                    .iter()
                    .map(|trace| trace.id.as_str().to_owned())
                    .collect();
                (graph.id.as_str().to_owned(), names)
            })
            .collect(),
    );
    project
}

pub(super) fn run(path: &Path, dir: Option<&Path>) -> ExitCode {
    let name = path.display();
    let Some(kind) = file_kind(path) else {
        return ExitCode::from(2);
    };
    // Resolve the script before switching to the project directory. The
    // parser accepts raw bytes so E1004 keeps the original byte position.
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("{name}:{}", startup_error(path, error.kind()));
            return ExitCode::FAILURE;
        }
    };
    let project = match dir {
        None => None,
        Some(dir) => match open_project(path, dir) {
            Ok((session, graphs)) => Some(snapshot(session, graphs)),
            Err(error) => {
                eprintln!("{error}");
                return ExitCode::FAILURE;
            }
        },
    };
    let file = parse(kind, &bytes);
    let errors = diagnostics(kind, &file, project.as_ref());
    for error in &errors {
        eprintln!(
            "{name}:{}:{}: {}: {}",
            error.at.line, error.at.column, error.code, error.message
        );
    }
    if !errors.is_empty() {
        return ExitCode::FAILURE;
    }
    if kind == FileKind::Function {
        notes(path, &file);
    }
    ExitCode::SUCCESS
}

// Use the same parsed documentation as Help. Missing descriptions are
// notes, so a valid definition still checks successfully (language.md 6).
fn notes(path: &Path, file: &Parsed<'_>) {
    let mut catalog = Catalog::default();
    if catalog.add_functions(file).is_err() {
        return;
    }
    for statement in &file.statements {
        let StatementKind::Function {
            name,
            inputs,
            parameters,
            ..
        } = &statement.kind
        else {
            continue;
        };
        let Some(Page::User(function)) = catalog.lookup(name.text) else {
            continue;
        };
        let tokens = inputs.iter().chain(parameters);
        let arguments = function.inputs.iter().chain(&function.parameters);
        for (token, argument) in tokens.zip(arguments) {
            if argument.doc.as_deref().is_none_or(str::is_empty) {
                eprintln!(
                    "{}:{}:{}: note: missing description for '{}' in '{}'",
                    path.display(),
                    token.start.line,
                    token.start.column,
                    token.text,
                    name.text
                );
            }
        }
    }
}
