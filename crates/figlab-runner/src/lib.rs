//! Shared, ordered command execution (language.md 8 and spec.md 6.7.1).
//!
//! The compute side owns the arrays. The host owns the graph model and
//! filesystem. Await each host reply before starting the next statement.

mod builtin;
mod eval;
mod functions;
pub use functions::FunctionErrors;
pub mod points;
mod prepare;
pub use figlab_lang::{error_summary, functions::procedure_memory};

use figlab_core::store::{OnConflict, Store};
use figlab_graph::{GraphError, Operation};
use figlab_io::{FileMetadata, ImportError, import_csv};
use figlab_lang::{
    help::{Catalog, Page},
    lexer::{Diagnostic, Position},
    parser::{FileKind, StatementKind, parse},
};
use prepare::Action;
use std::collections::BTreeSet;

// Decimal GB, as in spec.md 13. Saved sources share the data budget.
const LIMIT: usize = 2_000_000_000;

/// A file read by the host. The command supplies its original name.
pub struct Input {
    /// Unmodified file bytes.
    pub bytes: Vec<u8>,
    /// Milliseconds since the Unix epoch.
    pub modified_ms: i64,
}

/// Failures at the SVG boundary. Only write failures point at the file name.
#[derive(Debug)]
pub enum ExportError {
    /// The graph could not be resolved.
    Graph(GraphError),
    /// A trace now references arrays of different lengths.
    LengthMismatch,
    /// The output could not be written.
    File(String),
}

/// Boundary between command execution and the browser or CLI.
///
/// Each request must either succeed or leave the host unchanged.
/// A browser implementation can await a reply on the worker thread.
/// The native implementation can return a ready result after a direct call.
pub trait Host {
    /// Write one expression result to the execution log.
    fn log(&mut self, value: &dyn std::fmt::Display);
    /// Show a help page without changing the project.
    fn show_help(&mut self, page: Page<'_>);
    /// Verify that the named source directory is accessible.
    fn check_source(&mut self, source: &str) -> impl Future<Output = Result<(), String>>;
    /// Read a single file from a registered source.
    fn read_csv(&mut self, source: &str, file: &str)
    -> impl Future<Output = Result<Input, String>>;
    /// Apply one operation on the owner of the graph model (ADR 0016).
    fn apply(&mut self, operation: Operation) -> impl Future<Output = Result<(), GraphError>>;
    /// Resolve the graph, select its data at export resolution and write the SVG.
    fn export_svg(
        &mut self,
        graph: &str,
        file: &str,
        store: &Store,
    ) -> impl Future<Output = Result<(), ExportError>>;
}

/// First failing statement and its physical source position.
#[derive(Debug, PartialEq, Eq)]
pub struct RunError {
    /// File in procedures/ for an error inside a function body.
    pub procedure: Option<String>,
    /// Stable code from spec/errors.json.
    pub code: &'static str,
    /// Physical line and column.
    pub at: Position,
    /// English description without the location and code.
    pub message: String,
}

impl RunError {
    fn new(code: &'static str, at: Position, message: impl Into<String>) -> Self {
        Self {
            procedure: None,
            code,
            at,
            message: message.into(),
        }
    }

    fn file(at: Position, name: &str, reason: String) -> Self {
        Self::new(
            "E5007",
            at,
            format!("cannot read or write '{name}': {reason}"),
        )
    }

    fn graph(at: Position, error: GraphError) -> Self {
        let text = error.to_string();
        Self::new(
            error.code(),
            at,
            text.strip_prefix(&format!("{}: ", error.code()))
                .unwrap_or(&text),
        )
    }
}

impl From<Diagnostic> for RunError {
    fn from(error: Diagnostic) -> Self {
        Self::new(error.code, error.at, error_summary(error.code))
    }
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(name) = &self.procedure {
            write!(f, "procedures/{name}:")?;
        }
        write!(
            f,
            "{}:{}: {}: {}",
            self.at.line, self.at.column, self.code, self.message
        )
    }
}

impl std::error::Error for RunError {}

/// A fresh session starts in the root folder with no registered sources.
/// Reuse the session and host together to retain successful statements.
#[derive(Debug, Default)]
pub struct Session {
    store: Store,
    sources: BTreeSet<String>,
    functions: std::sync::Arc<functions::Snapshot>,
    help: Catalog,
}

impl Session {
    /// Borrow the current arrays for rendering or inspection.
    pub fn store(&self) -> &Store {
        &self.store
    }

    /// Work with the same data as the command interpreter in the compute worker.
    pub fn store_mut(&mut self) -> &mut Store {
        &mut self.store
    }

    /// Source names are global to the session and independent of folders.
    pub fn sources(&self) -> impl Iterator<Item = &str> {
        self.sources.iter().map(String::as_str)
    }

    /// Run a command file up to the first error. Earlier successful commands
    /// remain in effect even if a later statement fails to parse.
    pub async fn run(&mut self, host: &mut impl Host, source: &[u8]) -> Result<(), RunError> {
        let file = parse(FileKind::Command, source);
        let sources = self.functions.clone();
        let functions =
            functions::Functions::new(&sources, LIMIT.saturating_sub(self.store.value_bytes()))?;
        let first = file.errors.first().copied();
        for statement in &file.statements {
            if let Some(error) = first
                && error.at <= statement.start
            {
                return Err(error.into());
            }
            if matches!(statement.kind, StatementKind::Command { .. }) {
                let action = prepare::prepare(&file, statement)?;
                self.execute(host, action).await?;
            } else {
                eval::statement(&mut self.store, &functions, &file, statement, host)?;
            }
        }
        first.map_or(Ok(()), |error| Err(error.into()))
    }

    async fn execute(&mut self, host: &mut impl Host, action: Action<'_>) -> Result<(), RunError> {
        match action {
            Action::Help(None) => host.show_help(Page::Index(&self.help)),
            Action::Help(Some(name)) => {
                let page = self.help.lookup(name.text).ok_or_else(|| {
                    RunError::new(
                        "E3001",
                        name.start,
                        format!(
                            "unknown help topic '{}'. Use `help` to list names.",
                            name.text
                        ),
                    )
                })?;
                host.show_help(page);
            }
            Action::Source(name) => {
                if !self.sources.contains(name.text) {
                    host.check_source(name.text)
                        .await
                        .map_err(|e| RunError::file(name.start, name.text, e))?;
                    self.sources.insert(name.text.into());
                }
            }
            Action::Load {
                source,
                file,
                at,
                replace,
            } => {
                if !self.sources.contains(source.text) {
                    return Err(RunError::new(
                        "E3001",
                        source.start,
                        format!("undefined source '{}'", source.text),
                    ));
                }
                let input = host
                    .read_csv(source.text, &file)
                    .await
                    .map_err(|e| RunError::file(at, &file, e))?;
                let meta = FileMetadata {
                    name: &file,
                    modified_ms: input.modified_ms,
                };
                let conflict = if replace {
                    OnConflict::Replace
                } else {
                    OnConflict::Reject
                };
                import_csv(&mut self.store, &input.bytes[..], meta, conflict).map_err(
                    |e| match e {
                        ImportError::File { reason, .. } => RunError::file(at, &file, reason),
                        ImportError::Name(error) => {
                            RunError::new(error.code(), at, error_summary(error.code()))
                        }
                    },
                )?;
            }
            Action::Graph { graph, at, replace } => {
                host.apply(Operation::CreateGraph {
                    graph: *graph,
                    replace,
                })
                .await
                .map_err(|e| RunError::graph(at, e))?;
            }
            Action::Plot {
                graph,
                x,
                y,
                replace,
            } => {
                let lookup = |name: figlab_lang::lexer::Token<'_>| {
                    self.store.array(name.text).map_err(|e| {
                        RunError::new(
                            e.code(),
                            name.start,
                            format!("{} '{}'", error_summary(e.code()), name.text),
                        )
                    })
                };
                let vertical = lookup(y)?;
                let horizontal = lookup(x)?;
                if horizontal.array.len() != vertical.array.len() {
                    return Err(RunError::new(
                        "E5003",
                        x.start,
                        format!("'{}' and '{}' have different lengths", y.text, x.text),
                    ));
                }
                let trace = figlab_graph::Trace::line(y.text, horizontal.path, vertical.path)
                    .map_err(|e| RunError::graph(y.start, e))?;
                let target = figlab_graph::Name::new(graph.text)
                    .map_err(|e| RunError::graph(graph.start, e))?;
                host.apply(Operation::AddTrace {
                    graph: target,
                    trace,
                    replace,
                })
                .await
                .map_err(|error| {
                    let at = if matches!(error, GraphError::Exists(_)) {
                        y.start
                    } else {
                        graph.start
                    };
                    RunError::graph(at, error)
                })?;
            }
            Action::Export { graph, file, at } => {
                host.export_svg(graph.text, &file, &self.store)
                    .await
                    .map_err(|error| match error {
                        ExportError::Graph(error) => RunError::graph(graph.start, error),
                        ExportError::LengthMismatch => RunError::new(
                            "E5003",
                            graph.start,
                            format!(
                                "a trace in '{}' has arrays of different lengths",
                                graph.text
                            ),
                        ),
                        ExportError::File(reason) => RunError::file(at, &file, reason),
                    })?;
            }
        }
        Ok(())
    }
}
