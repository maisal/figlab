//! Shared, ordered command execution (language.md 8 and spec.md 6.7.1).
//!
//! The compute side owns the arrays. The host owns the graph model and
//! filesystem. Await each host reply before starting the next statement.

pub mod bars;
mod builtin;
mod eval;
mod fitting;
mod functions;
mod imports;
pub use functions::FunctionErrors;
pub use imports::Import;
pub mod points;
mod prepare;
mod table;
pub use figlab_lang::{error_summary, functions::procedure_memory};
pub use table::stage_table;

use figlab_core::{names::NameError, store::Store};
use figlab_graph::{Graph, GraphError, Operation};
use figlab_lang::{
    help::{Catalog, Page},
    lexer::{Diagnostic, Position, Token},
    parser::{FileKind, Parsed, StatementKind, parse},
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
    /// A saved calendar no longer matches the current X data.
    InvalidCalendar,
    /// A saved fit no longer describes a valid overlay.
    Overlay(figlab_core::fit::OverlayError),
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
    /// List regular file names in the registered source, without following links.
    fn files(&mut self, source: &str) -> impl Future<Output = Result<Vec<String>, String>>;
    /// Read a single file within the current import budget.
    fn read_file(
        &mut self,
        source: &str,
        file: &str,
        budget: usize,
    ) -> impl Future<Output = Result<Input, String>>;
    /// Read the graph for a single edit. An asynchronous owner must reject a
    /// stale edit if the graph changes before the following apply.
    fn graph(&mut self, id: &str) -> impl Future<Output = Option<figlab_graph::Graph>>;
    /// Apply one operation on the owner of the graph model (ADR 0016).
    fn apply(&mut self, operation: Operation) -> impl Future<Output = Result<(), GraphError>>;
    /// Resolve the graph, select its data at export resolution and write the SVG.
    /// The working budget excludes live arrays and procedure files.
    fn export_svg(
        &mut self,
        graph: &str,
        file: &str,
        store: &Store,
        budget: usize,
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

async fn target_graph(host: &mut impl Host, graph: Token<'_>) -> Result<Graph, RunError> {
    host.graph(graph.text).await.ok_or_else(|| {
        RunError::new(
            "E3001",
            graph.start,
            format!("undefined name '{}'", graph.text),
        )
    })
}

/// A fresh session starts in the root folder with no registered sources.
/// Reuse the session and host together to retain successful statements.
#[derive(Debug, Default)]
pub struct Session {
    store: Store,
    reserved: usize,
    sources: BTreeSet<String>,
    functions: std::sync::Arc<functions::Snapshot>,
    help: Catalog,
}

impl Session {
    /// Reserve memory held by the host, including worker undo snapshots.
    pub fn with_reserved(reserved: usize) -> Self {
        Self {
            reserved,
            ..Self::default()
        }
    }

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
        let mut functions = functions::Functions::new(
            &sources,
            LIMIT
                .saturating_sub(self.reserved)
                .saturating_sub(self.store.value_bytes()),
        )?;
        // Expressions, fit commands and bar ordering all reserve this
        // space for the duration of a run.
        functions.bytes = functions.bytes.saturating_add(self.reserved);
        let first = file.errors.first().copied();
        for statement in &file.statements {
            if let Some(error) = first
                && error.at <= statement.start
            {
                return Err(error.into());
            }
            if let StatementKind::Command { name, .. } = &statement.kind
                && name.text == "fit"
            {
                fitting::run(&mut self.store, &functions, &file, statement, host)?;
            } else if matches!(statement.kind, StatementKind::Command { .. }) {
                let action = prepare::prepare(&file, statement)?;
                self.execute(host, action, &file, &functions).await?;
            } else {
                eval::statement(&mut self.store, &functions, &file, statement, host, 0)?;
            }
        }
        first.map_or(Ok(()), |error| Err(error.into()))
    }

    async fn execute(
        &mut self,
        host: &mut impl Host,
        action: Action<'_>,
        file: &Parsed<'_>,
        functions: &functions::Functions<'_>,
    ) -> Result<(), RunError> {
        match action {
            Action::ChangeFolder(path, at) => {
                self.store.change_folder(&path).map_err(|e| {
                    RunError::new(
                        e.code(),
                        at,
                        format!("{} '{path}'", error_summary(e.code())),
                    )
                })?;
            }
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
            Action::Source(_) | Action::Load { .. } => self.import(host, action).await?,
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
                trace: (trace, trace_at),
                color,
                replace,
            } => {
                let lookup = |name: &prepare::Column<'_>| {
                    self.store.array(&name.path).map_err(|e| {
                        if matches!(e, NameError::Undefined(_)) {
                            return eval::missing(&self.store, name.parts, false);
                        }
                        RunError::new(
                            e.code(),
                            name.parts[0].start,
                            format!("{} '{}'", error_summary(e.code()), name.path),
                        )
                    })
                };
                let vertical = lookup(&y)?;
                let horizontal = lookup(&x)?;
                if horizontal.array.len() != vertical.array.len() {
                    return Err(RunError::new(
                        "E5003",
                        x.parts[0].start,
                        format!("'{}' and '{}' have different lengths", y.path, x.path),
                    ));
                }
                let mut trace = figlab_graph::Trace::line(&trace, horizontal.path, vertical.path)
                    .map_err(|e| RunError::graph(trace_at, e))?;
                trace.style.color = color;
                let target = target_graph(host, graph).await?;
                // Leave duplicate IDs to the host's AddTrace operation.
                // It rejects them before it checks the proposed trace.
                let duplicate = !replace && target.traces().iter().any(|old| old.id == trace.id);
                if !duplicate && !points::calendar_matches(&self.store, &target, Some(&trace)) {
                    return Err(RunError::new(
                        "E4005",
                        x.parts[0].start,
                        "a calendar axis requires the same date-time X column and origin",
                    ));
                }
                host.apply(Operation::AddTrace {
                    graph: target.id,
                    trace,
                    replace,
                })
                .await
                .map_err(|error| {
                    let at = if matches!(error, GraphError::Exists(_)) {
                        trace_at
                    } else {
                        graph.start
                    };
                    RunError::graph(at, error)
                })?;
            }
            Action::Bars { graph, plot } => {
                plot.run(host, &self.store, graph, self.procedure_budget())
                    .await?;
            }
            Action::Unplot { graph, trace } => {
                let target = target_graph(host, graph).await?;
                let id = figlab_graph::Name::new(trace.text)
                    .map_err(|e| RunError::graph(trace.start, e))?;
                host.apply(Operation::RemoveTrace {
                    graph: target.id,
                    trace: id,
                })
                .await
                .map_err(|error| RunError::graph(trace.start, error))?;
            }
            Action::Axis { graph, edit } => {
                let target = target_graph(host, graph).await;
                let target = edit.update(target, &self.store, file, functions)?;
                host.apply(Operation::CreateGraph {
                    graph: target,
                    replace: true,
                })
                .await
                .map_err(|e| RunError::graph(graph.start, e))?;
            }
            Action::Overlay {
                graph,
                trace,
                folder,
                at,
            } => {
                let target = target_graph(host, graph).await?;
                let mut line = target
                    .traces()
                    .iter()
                    .find(|t| t.id.as_str() == trace.text)
                    .ok_or_else(|| {
                        RunError::new(
                            "E3001",
                            trace.start,
                            format!("undefined trace '{}'", trace.text),
                        )
                    })?
                    .clone();
                if let Some(path) = &folder {
                    if let Some(bars) = &target.axes.bars {
                        let code = if bars.labels().is_some() {
                            "E5010"
                        } else {
                            "E4005"
                        };
                        return Err(RunError::new(code, at, "a fit overlay needs a line trace"));
                    }
                    // Inputs may have changed since the plot command. Keep
                    // clearing possible even if the saved binding is stale.
                    let rows = |name: &str| {
                        self.store.array(name).map(|c| c.array.len()).map_err(|e| {
                            RunError::new(
                                e.code(),
                                trace.start,
                                format!("{} '{}'", error_summary(e.code()), name),
                            )
                        })
                    };
                    if rows(line.x.as_str())? != rows(line.y.as_str())? {
                        return Err(RunError::new(
                            "E5003",
                            trace.start,
                            "trace arrays have different lengths",
                        ));
                    }
                    if !points::calendar_matches(&self.store, &target, None) {
                        return Err(RunError::new(
                            "E4005",
                            at,
                            "the calendar axis no longer matches the X column and origin",
                        ));
                    }
                    figlab_core::fit::stored_overlay(&self.store, path.as_str())
                        .map_err(|e| RunError::new(e.code(), at, e.to_string()))?;
                }
                line.overlay = folder;
                host.apply(Operation::AddTrace {
                    graph: target.id,
                    trace: line,
                    replace: true,
                })
                .await
                .map_err(|e| RunError::graph(trace.start, e))?;
            }
            Action::Export { graph, file, at } => {
                host.export_svg(graph.text, &file, &self.store, self.procedure_budget())
                    .await
                    .map_err(|error| match error {
                        ExportError::Graph(error) => RunError::graph(graph.start, error),
                        ExportError::Overlay(e) => {
                            RunError::new(e.code(), graph.start, e.to_string())
                        }
                        ExportError::InvalidCalendar => RunError::new(
                            "E4005",
                            graph.start,
                            "the calendar axis no longer matches the X column and origin",
                        ),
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
