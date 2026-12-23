//! Keep the shared project codec in the compute worker. The host supplies
//! immutable File slices on read and collects bounded Blob parts on write.
use super::imports::PendingImport;
use super::{Buffer, Graph, Samples, extreme, file_error};
use figlab_core::{shaped::Shape, store::Metadata};
use figlab_graph::Model;
use figlab_io::project::{Folder, Project, Stage};
use figlab_lang::parser::{FileKind, format};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{self, BufReader, BufWriter, Read, Write},
};
use wasm_bindgen::prelude::*;

const CHUNK: usize = 128 * 1024;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(typescript_type = "object")]
    pub type Files;
    #[wasm_bindgen(method, catch)]
    fn size(this: &Files, path: &str) -> Result<f64, JsValue>;
    #[wasm_bindgen(method, catch)]
    fn readAt(this: &Files, path: &str, offset: f64, bytes: &mut [u8]) -> Result<usize, JsValue>;
    #[wasm_bindgen(method, catch)]
    fn begin(this: &Files, path: &str) -> Result<bool, JsValue>;
    #[wasm_bindgen(method, catch)]
    fn append(this: &Files, bytes: &[u8]) -> Result<(), JsValue>;
}

fn failed(_: JsValue) -> io::Error {
    io::Error::other("project file missing or inaccessible")
}

struct Input<'a> {
    files: &'a Files,
    path: String,
    offset: u64,
}

impl Read for Input<'_> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let limit = bytes.len().min(CHUNK);
        let n = self
            .files
            .readAt(&self.path, self.offset as f64, &mut bytes[..limit])
            .map_err(failed)?;
        if n > limit {
            return Err(io::Error::other("invalid read size"));
        }
        self.offset += n as u64;
        Ok(n)
    }
}

impl Folder for Files {
    fn file(&self, path: &str) -> io::Result<(u64, Box<dyn Read + '_>)> {
        let size = self.size(path).map_err(failed)?;
        let input = Input {
            files: self,
            path: path.into(),
            offset: 0,
        };
        Ok((
            size as u64,
            Box::new(BufReader::with_capacity(CHUNK, input)),
        ))
    }
}

struct Output<'a>(&'a Files);

impl Write for Output<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let n = bytes.len().min(CHUNK);
        self.0.append(&bytes[..n]).map_err(failed)?;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Stage for Output<'_> {
    fn file(
        &mut self,
        path: &str,
        encode: &dyn Fn(&mut dyn Write) -> io::Result<()>,
    ) -> io::Result<()> {
        if !self.0.begin(path).map_err(failed)? {
            return Ok(());
        }
        let mut out = BufWriter::with_capacity(CHUNK, Output(self.0));
        encode(&mut out)?;
        out.flush()
    }
}

/// Quick Plot supports a single table of numeric, timestamp or text vectors.
pub(super) fn column_info(
    name: &str,
    data: &figlab_core::data::Array,
    label: Option<&str>,
) -> Option<Value> {
    let Shape::Vector(count) = data.shape() else {
        return None;
    };
    let mut info = json!({"name":name, "label":label, "unit":data.unit(),
                "count":count, "min":null, "max":null});
    match data.samples() {
        Buffer::Text(values) => {
            info["type"] = json!("string");
            info["missing"] = json!(values.iter().filter(|s| s.is_none()).count());
        }
        Buffer::Float64(values) | Buffer::DateTime(values) => {
            let date = matches!(data.samples(), Buffer::DateTime(_));
            info["type"] = json!(if date { "datetime" } else { "number" });
            info["missing"] = json!(values.iter().filter(|n| n.is_nan()).count());
            let first = values.iter().find(|v| v.is_finite());
            info["hasFinite"] = json!(first.is_some());
            if date && let Some(&origin) = first {
                info["origin"] = json!(origin);
            }
            let min = values.iter().copied().fold(f64::INFINITY, f64::min);
            let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            if min <= max {
                info["min"] = extreme(min);
                info["max"] = extreme(max);
            }
        }
        _ => return None,
    }

    Some(info)
}

impl Samples {
    pub(super) fn restored(project: Project, file: String) -> Self {
        let mut origins = BTreeMap::new();
        let mut columns = Vec::new();
        let mut files = BTreeMap::new();
        let initial = figlab_runner::Import::initial_drop(&project);
        let mut table_rows = project
            .graphs
            .graphs()
            .first()
            .and_then(|graph| graph.traces().first())
            .and_then(|trace| project.store.data(trace.x.as_str()).ok())
            .and_then(|array| match array.shape() {
                Shape::Vector(n) => Some(n),
                _ => None,
            });
        let store = &project.store;
        for (path, meta) in store.index().entries {
            let Metadata::Array {
                shape: Shape::Vector(count),
                ..
            } = meta
            else {
                continue;
            };
            let Some((folder, name)) = path.rsplit_once('.') else {
                continue;
            };
            let Ok(data) = store.data(&path) else {
                continue;
            };
            let note = data
                .note_lines()
                .next()
                .and_then(|line| serde_json::from_str::<Value>(line).ok())
                .unwrap_or_default();
            if let (Some(file), Some(time)) = (note["file"].as_str(), note["modified_ms"].as_i64())
            {
                // A Quick Plot drop is the first load in its project.
                // Other sources can contain unrelated files with the same name.
                if folder == "root"
                    && initial
                        .as_ref()
                        .is_some_and(|(first, names)| first == file && names.contains(name))
                {
                    files.insert(file.to_owned(), time);
                }
            }
            let Some(info) = column_info(name, data, note["label"].as_str()) else {
                continue;
            };
            if let Some(origin) = info["origin"].as_f64() {
                origins.insert(path.clone(), origin);
            }
            if folder == store.current_folder() && count == *table_rows.get_or_insert(count) {
                columns.push(info);
            }
        }
        let summary = json!({"columns":columns, "folder": store.current_folder(),
            "graph":project.graphs.graphs().first(), "graphs":project.graphs.graphs().len(),
            "sources":project.sources, "files":files})
        .to_string();
        let table_bytes = store
            .value_bytes()
            .saturating_add(project.history.capacity())
            .saturating_add(summary.capacity())
            .saturating_add(
                table_rows
                    .unwrap_or_default()
                    .saturating_mul(columns.len())
                    .saturating_mul(16),
            );
        Self {
            table_folder: store.current_folder().to_owned(),
            file,
            project,
            lines: Default::default(),
            bars: None,
            table_bytes,
            origins,
            summary,
        }
    }
}

/// Only a successful manifest close can advance the saved baseline.
#[wasm_bindgen]
pub struct SavedProject {
    graphs: Model,
    commands: String,
}

#[wasm_bindgen]
impl Samples {
    /// Quick Plot registers its accepted file as the first source.
    pub fn register_drop(&mut self) {
        self.project.sources.insert("raw".into());
    }

    /// Check the command against the active project's source registry.
    pub fn start_import(&self, command: &str, occupied: usize) -> Result<PendingImport, JsError> {
        Ok(PendingImport(figlab_runner::Import::for_project(
            &self.project,
            command.as_bytes(),
            occupied,
        )?))
    }

    /// Publish checked additions directly in the folder project.
    pub fn finish_import(&mut self, pending: PendingImport) -> Result<Vec<String>, JsError> {
        let summary: Value = serde_json::from_str(&self.summary)?;
        let current = &self.table_folder;
        let displayed = summary["columns"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|column| column["name"].as_str())
            .map(|name| format!("{current}.{name}"))
            .collect();
        pending.0.commit_project(&mut self.project, &displayed)?;
        self.refresh_plot_data();
        Ok(self.project.store.index().entries.into_keys().collect())
    }

    /// Return the portable names without any file handles.
    pub fn source_names(&self) -> Vec<String> {
        self.project.sources.iter().cloned().collect()
    }

    /// Load a complete snapshot without running its history.
    pub fn open_project(files: &Files, name: String, budget: usize) -> Result<Samples, JsError> {
        let project = Project::read_with_budget(files, budget).map_err(|e| file_error(&name, e))?;
        Ok(Self::restored(project, name))
    }

    /// The graph comes from the main thread. Preserve all other graphs,
    /// procedures and variables, even when Quick Plot cannot display them.
    #[allow(clippy::too_many_arguments)]
    pub fn stage_project(
        &mut self,
        files: &Files,
        revision: u64,
        now: u64,
        graph: Option<String>,
        history: Option<String>,
        fresh: bool,
        remove_graph: Option<String>,
    ) -> Result<SavedProject, JsError> {
        let project = &mut self.project;
        let history = history
            .map(|commands| {
                format(FileKind::Command, commands.as_bytes())
                    .map_err(|_| file_error(&self.file, "invalid command history"))
            })
            .transpose()?;
        let previous = project.graphs.clone();
        if graph.is_some() || remove_graph.is_some() {
            let mut graphs = project.graphs.graphs().to_vec();
            if let Some(id) = remove_graph {
                graphs.retain(|g| g.id.as_str() != id);
            }
            if let Some(graph) = graph {
                let graph: Graph = serde_json::from_str(&graph)?;
                graphs.retain(|g| g.id != graph.id);
                graphs.push(graph);
            }
            project.graphs = Model::try_from(graphs)?;
        }
        if fresh {
            project.sources.insert("raw".into());
            if project.created_ms == 0 {
                project.created_ms = now;
            }
        }
        let length = project.history.len();
        let commands = history.unwrap_or_default();
        project.history.push_str(&commands);
        project.modified_ms = project.modified_ms.max(now);
        let result = project.stage(&mut Output(files), revision);
        project.history.truncate(length);
        project.history.shrink_to_fit();
        let graphs = std::mem::replace(&mut project.graphs, previous);
        result.map_err(|e| file_error(&self.file, e))?;
        Ok(SavedProject { graphs, commands })
    }

    /// A host with undo keeps its entire editable suffix across saves.
    /// Only the history present on open belongs to the fixed prefix.
    pub fn accept_save(&mut self, saved: SavedProject, keep_prefix: Option<bool>) -> usize {
        self.project.graphs = saved.graphs;
        if keep_prefix != Some(true) {
            self.project.history.push_str(&saved.commands);
        }
        self.project.graphs.graphs().len()
    }
}
