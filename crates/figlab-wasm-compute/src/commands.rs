//! Execute one statement at a time. The main thread must apply the returned
//! graph operation or finish the SVG before requesting the next statement.
use super::{Graph, Operation, Samples, Store};
use figlab_core::{shaped::Shape, store::Metadata};
use figlab_graph::{GraphError, Name};
use figlab_io::project::Project;
use figlab_lang::{
    help::Page,
    parser::{ExprKind, FileKind, Parsed, StatementKind, format, parse},
};
use figlab_runner::{
    ExportError, Host, Input, Session,
    points::{calendar_matches, time_origin},
};
use serde_json::json;
use std::{
    future::Future,
    pin::pin,
    task::{Context, Poll, Waker},
};
use wasm_bindgen::prelude::*;

#[derive(Default)]
pub(super) struct Command {
    current: Option<Graph>,
    operation: Option<Operation>,
    export: Option<String>,
    log: Vec<String>,
}

impl Host for Command {
    fn log(&mut self, value: &dyn std::fmt::Display) {
        self.log.push(value.to_string());
    }

    fn show_help(&mut self, help: Page<'_>) {
        self.log.push(help.to_string());
    }

    // Imports use the chunked, cancellable worker protocol.
    async fn check_source(&mut self, _: &str) -> Result<(), String> {
        Err("use a source grant".into())
    }

    async fn files(&mut self, _: &str) -> Result<Vec<String>, String> {
        Err("use a source grant".into())
    }

    async fn read_file(&mut self, _: &str, _: &str, _: usize) -> Result<Input, String> {
        Err("use a source grant".into())
    }

    async fn graph(&mut self, id: &str) -> Option<Graph> {
        self.current.clone().filter(|g| g.id.as_str() == id)
    }

    async fn apply(&mut self, op: Operation) -> Result<(), GraphError> {
        self.operation = Some(op);
        Ok(())
    }

    async fn export_svg(
        &mut self,
        id: &str,
        file: &str,
        store: &Store,
        _budget: usize,
    ) -> Result<(), ExportError> {
        let name = Name::new(id).map_err(ExportError::Graph)?;
        let graph = self
            .current
            .as_ref()
            .filter(|g| g.id == name)
            .ok_or(ExportError::Graph(GraphError::Undefined(name)))?;
        if !calendar_matches(store, graph, None) {
            return Err(ExportError::InvalidCalendar);
        }
        self.export = Some(file.to_owned());
        Ok(())
    }
}

impl Samples {
    fn edited_column<'a>(&self, script: &Parsed<'a>, kind: &StatementKind<'a>) -> Option<String> {
        let parts = match kind {
            StatementKind::Define { target, .. } => target,
            StatementKind::Assign { target, .. } => {
                let base = match script[*target].kind {
                    ExprKind::Index { base, .. } => base,
                    _ => *target,
                };
                let ExprKind::Ref(parts) = &script[base].kind else {
                    return None;
                };
                parts
            }
            _ => return None,
        };
        let path = parts
            .iter()
            .map(|part| part.text)
            .collect::<Vec<_>>()
            .join(".");
        let (folder, name) = self.project.store.resolve(&path).ok()?.rsplit_once('.')?;
        (folder == self.table_folder).then(|| name.to_owned())
    }

    pub(super) fn refresh_plot_data(&mut self) {
        self.lines = Default::default();
        self.origins.clear();
        for path in self.project.store.index().entries.keys() {
            if let Some(t) = time_origin(&self.project.store, path) {
                self.origins.insert(path.clone(), t);
            }
        }
    }
}

#[wasm_bindgen]
impl Samples {
    /// Install the complete snapshot accepted by the function checker.
    pub fn use_procedures(&mut self, files: super::functions::FunctionFiles) {
        self.project.procedures = files.sources;
    }

    /// Execute a script in a fresh, empty project without a dropped table.
    pub fn blank() -> Self {
        Self::restored(Project::new(0), String::new())
    }

    /// Move a corrected table into its own folder before building traces.
    pub fn relocate(&mut self, folder: &str) -> Result<(), JsError> {
        if folder != "root" {
            self.table_folder = folder.to_owned();
            let staged = std::mem::take(&mut self.project.store);
            let store = &mut self.project.store;
            store
                .create_folder(folder, super::OnConflict::Reject)
                .map_err(super::name_error)?;
            store
                .merge_import(staged, Some(folder), super::OnConflict::Reject)
                .map_err(super::name_error)?;
            store.change_folder(folder).map_err(super::name_error)?;
            self.refresh_plot_data();
        }
        Ok(())
    }

    /// Only call after the graph owner accepts the corrected table.
    pub fn accept_correction(&mut self, prior: &mut Samples, replace: bool) -> Result<(), JsError> {
        let staged = std::mem::take(&mut self.project.store);
        let folder = staged.current_folder().to_owned();
        let policy = if replace {
            super::OnConflict::Replace
        } else {
            super::OnConflict::Reject
        };
        let store = &mut prior.project.store;
        store
            .merge_import(staged, Some("root"), policy)
            .map_err(super::name_error)?;
        if !replace {
            store.change_folder(&folder).map_err(super::name_error)?;
        }
        std::mem::swap(&mut self.project, &mut prior.project);
        self.refresh_plot_data();
        Ok(())
    }

    /// Scope a table read to the displayed folder. The worker restores
    /// the script's current folder before it accepts the next request.
    pub fn table_scope(&mut self, folder: Option<String>) -> Result<String, JsError> {
        let folder = folder.as_deref().unwrap_or(&self.table_folder);
        let store = &mut self.project.store;
        let previous = store.current_folder().to_owned();
        store.change_folder(folder).map_err(super::name_error)?;
        Ok(previous)
    }

    /// Recompute statistics only for an edited column in the visible table.
    pub fn quick_column(&self, name: &str) -> Option<String> {
        let data = self
            .project
            .store
            .data(&format!("{}.{name}", self.table_folder))
            .ok()?;
        let note = data
            .note_lines()
            .next()
            .and_then(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .unwrap_or_default();
        super::project::column_info(name, data, note["label"].as_str()).map(|info| info.to_string())
    }

    /// Snapshot only names and types. The UI supplies the active graph
    /// and the checked signatures. Samples never leave the compute worker.
    pub fn editor_index(&self) -> String {
        let index = self.project.store.index();
        let entries: Vec<_> = index.entries.into_iter().map(|(path, metadata)| {
            match metadata {
                Metadata::Folder => json!({"kind":"folder","path":path}),
                Metadata::Text => json!({"kind":"variable","path":path,"type":"string"}),
                Metadata::Number => json!({"kind":"variable","path":path,"type":"number"}),
                Metadata::Array {element,shape,coordinates} => {
                    let sizes = match shape {
                        Shape::Vector(n) => vec![n],
                        Shape::Matrix{columns,rows} => vec![columns,rows],
                    };
                    json!({"kind":"array","path":path,"type":format!("{element:?}").to_ascii_lowercase(),
                        "shape":sizes,"coordinates":coordinates})
                }
            }
        }).collect();
        json!({"folder":index.current,"entries":entries,"sources":self.project.sources}).to_string()
    }

    /// Keep the full, checked set when editing one procedure in a project.
    pub fn procedure_text(&self) -> Result<String, JsError> {
        let mut files = std::collections::BTreeMap::new();
        for (name, bytes) in &self.project.procedures {
            files.insert(name, std::str::from_utf8(bytes)?);
        }
        Ok(serde_json::to_string(&files)?)
    }

    /// Only root names are needed for allocating unique result folders.
    pub fn root_paths(&self) -> Vec<String> {
        self.project
            .store
            .index()
            .entries
            .into_keys()
            .filter(|p| p.matches('.').count() == 1)
            .collect()
    }

    /// Return the saved prefix and the canonical unsaved commands.
    pub fn history(&self, pending: &str) -> Result<String, JsError> {
        let text = format(FileKind::Command, pending.as_bytes())
            .map_err(|_| JsError::new("Invalid command history"))?;
        Ok(format!("{}{text}", self.project.history))
    }

    /// Commands are single statements. In particular a second statement
    /// cannot read a graph before its owner accepts the first operation.
    pub fn command(
        &mut self,
        text: &str,
        graph: Option<String>,
        retained: Option<usize>,
    ) -> Result<String, JsError> {
        let parsed = parse(FileKind::Command, text.as_bytes());
        if let Some(&error) = parsed.errors.first() {
            return Err(figlab_runner::RunError::from(error).into());
        }
        let [statement] = parsed.statements.as_slice() else {
            return Err(JsError::new("Expected one statement"));
        };
        let name = match &statement.kind {
            StatementKind::Command { name, .. } => name.text,
            _ => "",
        };
        let mut host = Command {
            current: graph.as_deref().map(serde_json::from_str).transpose()?,
            ..Command::default()
        };
        let outside = self
            .stored_bytes()
            .saturating_sub(self.project.store.value_bytes())
            .saturating_add(retained.unwrap_or_default());
        let mut session = Session::with_reserved(outside);
        if !self.project.procedures.is_empty() {
            session.replace_functions(self.project.procedures.clone())?;
        }
        // The interpreter temporarily owns the store. Even an error must
        // give it back. This host only stages requests and never suspends.
        std::mem::swap(&mut self.project.store, session.store_mut());
        let result = {
            let mut run = pin!(session.run(&mut host, text.as_bytes()));
            run.as_mut().poll(&mut Context::from_waker(Waker::noop()))
        };
        std::mem::swap(&mut self.project.store, session.store_mut());
        match result {
            Poll::Ready(result) => result?,
            Poll::Pending => return Err(JsError::new("Incomplete command")),
        }
        let changed = matches!(name, "fit" | "cd")
            || matches!(
                statement.kind,
                StatementKind::Define { .. } | StatementKind::Assign { .. }
            );
        if changed && name != "cd" {
            self.refresh_plot_data();
        }
        let edited = self.edited_column(&parsed, &statement.kind);
        Ok(json!({"operation":host.operation,"export":host.export,"log":host.log,"changed":changed, "edited":edited}).to_string())
    }
}
