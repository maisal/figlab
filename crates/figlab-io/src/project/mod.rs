//! Versioned folder projects (spec.md 11, ADR 0003).
//!
//! A host supplies a snapshot on save and publishes a loaded project only
//! on success. The codec never opens sources or runs the history.

mod arrays;
#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(not(target_arch = "wasm32"))]
pub use native::{open, save};

use figlab_core::{
    data::Samples,
    names::validate_name,
    shaped::Shape,
    store::{Metadata, OnConflict::Reject, Store, Variable},
};
use figlab_graph::{Axes, Graph, Model, Name, Trace, model::Bars};
use figlab_lang::{
    functions::{check_functions, procedure_memory},
    parser::{FileKind, format, parse},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, BufReader, Read, Write},
};

/// The folder format has its own version, independent of the app.
pub const FORMAT_VERSION: u32 = 1;
const LIMIT: usize = 2_000_000_000;
const MANIFEST: &str = "manifest.json";

/// Find the first finite timestamp before selecting a range or filtering Y.
/// Both calendar and elapsed plots use seconds from this origin.
pub fn time_origin(store: &Store, path: &str) -> Option<f64> {
    let Samples::DateTime(times) = store.data(path).ok()?.samples() else {
        return None;
    };
    times.iter().copied().find(|t| t.is_finite())
}

/// Calendar traces share one date-time X column. Check the current data even
/// when the proposed trace would be the first one after removing all traces.
pub fn calendar_matches(store: &Store, graph: &Graph, proposed: Option<&Trace>) -> bool {
    let Some(saved) = graph.axes.x_time_origin else {
        return true;
    };
    let Some(x) = proposed
        .or_else(|| graph.traces().first())
        .map(|t| t.x.as_str())
    else {
        return true;
    };
    graph
        .traces()
        .iter()
        .filter(|trace| proposed.is_none_or(|next| next.id != trace.id))
        .all(|trace| trace.x.as_str() == x)
        && time_origin(store, x).and_then(Axes::calendar_origin) == Some(saved)
}

/// A complete snapshot. The graph owner supplies the model by value.
/// No file handles or permissions are part of this type.
pub struct Project {
    /// Application version that produced this snapshot.
    pub app_version: String,
    /// UTC milliseconds since the Unix epoch.
    pub created_ms: u64,
    /// UTC milliseconds since the Unix epoch.
    pub modified_ms: u64,
    /// Stored values, attributes and the current data folder.
    pub store: Store,
    /// The graph model, without transient view state.
    pub graphs: Model,
    /// Registered folder names. Access grants stay with the host.
    pub sources: BTreeSet<String>,
    /// File names including the .figf suffix and original UTF-8 bytes.
    pub procedures: BTreeMap<String, Vec<u8>>,
    /// Canonical commands, including final newlines.
    pub history: String,
}

impl Project {
    /// Create an empty project. The host owns the clock.
    pub fn new(now_ms: u64) -> Self {
        Self {
            app_version: env!("CARGO_PKG_VERSION").into(),
            created_ms: now_ms,
            modified_ms: now_ms,
            store: Store::default(),
            graphs: Model::default(),
            sources: BTreeSet::new(),
            procedures: BTreeMap::new(),
            history: String::new(),
        }
    }
}

/// Read a regular file from a single snapshot. The host checks path
/// containment and refuses links. Paths use forward slashes on all hosts.
pub trait Folder {
    /// Return the length in bytes and a reader for that file only.
    fn file(&self, path: &str) -> io::Result<(u64, Box<dyn Read + '_>)>;
}

/// A staging area for one save. Discard the entire stage on any error.
pub trait Stage {
    /// Encode a file to a writer chosen by the host. A host may compare
    /// before opening a writable stream and call the encoder again to save.
    fn file(
        &mut self,
        path: &str,
        encode: &dyn Fn(&mut dyn Write) -> io::Result<()>,
    ) -> io::Result<()>;
}

fn invalid(reason: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason.into())
}

fn bad(e: impl std::fmt::Debug) -> io::Error {
    invalid(format!("invalid project entry: {e:?}"))
}

fn at(path: &str, e: io::Error) -> io::Error {
    io::Error::new(e.kind(), format!("{path}: {e}"))
}

// Apply the reader's byte limit to the encoded document, including
// escaping, indentation and the final LF, before publishing any files.
struct Limited<'a> {
    output: &'a mut dyn Write,
    remaining: u64,
}

impl Write for Limited<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() as u64 > self.remaining {
            return Err(invalid("encoded JSON exceeds the memory budget"));
        }
        let n = self.output.write(bytes)?;
        self.remaining -= n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.output.flush()
    }
}

fn write_json<T: Serialize + ?Sized>(
    output: &mut dyn Write,
    value: &T,
    limit: u64,
) -> io::Result<()> {
    let mut writer = Limited {
        output,
        remaining: limit,
    };
    serde_json::to_writer_pretty(&mut writer, value)?;
    writer.write_all(b"\n")
}

fn json<T: Serialize + ?Sized>(stage: &mut impl Stage, path: &str, value: &T) -> io::Result<()> {
    stage.file(path, &|out| write_json(out, value, LIMIT as u64))
}

fn read_json<T: DeserializeOwned>(
    folder: &impl Folder,
    path: &str,
    budget: usize,
) -> io::Result<T> {
    let (size, reader) = folder.file(path)?;
    if size > budget as u64 {
        return Err(invalid(format!(
            "{path}: project data exceeds the memory budget"
        )));
    }
    serde_json::from_reader(BufReader::new(reader)).map_err(|e| at(path, invalid(e.to_string())))
}

fn read_bytes(
    folder: &impl Folder,
    path: &str,
    remaining: &mut usize,
    estimate: fn(usize) -> Option<usize>,
) -> io::Result<Vec<u8>> {
    let (size, reader) = folder.file(path)?;
    let cost = usize::try_from(size)
        .ok()
        .and_then(estimate)
        .filter(|cost| *cost <= *remaining)
        .ok_or_else(|| invalid(format!("{path}: project text exceeds the memory budget")))?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(size as usize).map_err(bad)?;
    reader.take(size + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != size {
        return Err(invalid(format!("{path}: file length changed")));
    }
    *remaining -= cost;
    Ok(bytes)
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind")]
enum Header {
    #[serde(rename = "figlab")]
    Project(Manifest),
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Manifest {
    format_version: u32,
    revision: u64,
    app_version: String,
    created_ms: u64,
    modified_ms: u64,
    current: String,
    graphs: Vec<String>,
    procedures: Vec<String>,
}

// A logical name cannot contain a dot or separator. Also exclude reserved
// device names so a project has the same meaning on Windows and Unix.
fn portable(name: &str) -> io::Result<()> {
    let base = name
        .split('.')
        .next()
        .unwrap()
        .trim_end()
        .to_ascii_uppercase();
    if matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (base.starts_with("COM") || base.starts_with("LPT"))
            && matches!(
                base.get(3..),
                Some("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
            )
    {
        return Err(invalid("reserved device name"));
    }
    Ok(())
}

fn unique<'a>(names: impl IntoIterator<Item = &'a str>, procedure: bool) -> io::Result<()> {
    let mut used = BTreeSet::new();
    for name in names {
        if procedure {
            if !name.ends_with(".figf")
                || name.starts_with('.')
                || name
                    .chars()
                    .any(|c| c.is_control() || "/\\:*?\"<>|".contains(c))
            {
                return Err(invalid("invalid procedure file name"));
            }
        } else {
            Name::new(name).map_err(bad)?;
        }
        portable(name)?;
        if !used.insert(name.to_lowercase()) {
            return Err(invalid("duplicate name in project"));
        }
    }
    Ok(())
}

/// Check source names before registration using the same portability
/// rules as the project manifest.
pub fn validate_source_names<'a>(names: impl IntoIterator<Item = &'a str>) -> io::Result<()> {
    unique(names, false)
}

/// Check one complete set of procedure file names before loading it.
/// Use bare UTF-8 names with a .figf suffix. Reject hidden files, path
/// separators, device names and names that differ only in case.
pub fn validate_procedure_names<'a>(names: impl IntoIterator<Item = &'a str>) -> io::Result<()> {
    unique(names, true)
}

impl Manifest {
    fn check(&self) -> io::Result<()> {
        if self.format_version != FORMAT_VERSION {
            return Err(invalid(format!(
                "unsupported project format version {}",
                self.format_version
            )));
        }
        if self.app_version.trim().is_empty()
            || self.modified_ms < self.created_ms
            || self.revision == 0
        {
            return Err(invalid("invalid project version or time"));
        }
        unique(self.graphs.iter().map(String::as_str), false)?;
        validate_procedure_names(self.procedures.iter().map(String::as_str))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
enum Child {
    Folder {
        name: String,
    },
    Array {
        name: String,
        text: bool,
    },
    Number {
        name: String,
        value: arrays::Number,
        note: String,
    },
    Text {
        name: String,
        value: String,
        note: String,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind")]
enum Directory {
    #[serde(rename = "folder")]
    Folder(Contents),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Contents {
    note: String,
    children: Vec<Child>,
}

fn data_path(path: &str) -> String {
    format!("data{}", path[4..].replace('.', "/"))
}

fn note(store: &Store, path: &str) -> io::Result<String> {
    Ok(store
        .note_lines(path)
        .map_err(bad)?
        .next()
        .unwrap_or_default()
        .to_owned())
}

impl Project {
    fn manifest(&self, revision: u64) -> Manifest {
        Manifest {
            format_version: FORMAT_VERSION,
            revision,
            app_version: self.app_version.clone(),
            created_ms: self.created_ms,
            modified_ms: self.modified_ms,
            current: self.store.current_folder().into(),
            graphs: self
                .graphs
                .graphs()
                .iter()
                .map(|g| g.id.as_str().to_owned())
                .collect(),
            procedures: self.procedures.keys().cloned().collect(),
        }
    }

    fn check(&self) -> io::Result<()> {
        let mut size = self.store.value_bytes().saturating_add(self.history.len());
        for bytes in self.procedures.values() {
            size = size.saturating_add(procedure_memory(bytes.len()).unwrap_or(usize::MAX));
        }
        if size > LIMIT {
            return Err(invalid("project data exceeds the memory budget"));
        }
        validate_source_names(self.sources.iter().map(String::as_str))?;
        let files: Vec<_> = self
            .procedures
            .values()
            .map(|s| parse(FileKind::Function, s))
            .collect();
        check_functions(&files).map_err(|_| invalid("invalid function definitions"))?;
        if format(FileKind::Command, self.history.as_bytes())
            .map_err(|_| invalid("invalid history"))?
            != self.history
        {
            return Err(invalid("history is not in canonical form"));
        }
        for graph in self.graphs.graphs() {
            if !calendar_matches(&self.store, graph, None) {
                return Err(invalid(
                    "the calendar axis no longer matches the X column and origin",
                ));
            }
            for trace in graph.traces() {
                if let Some(folder) = &trace.overlay {
                    figlab_core::fit::stored_overlay(&self.store, folder.as_str()).map_err(bad)?;
                }
                let bars = graph.axes.bars.as_ref();
                let x = trace.x.as_str();
                let rows = match bars {
                    Some(Bars::Group { .. } | Bars::Stack { .. } | Bars::Count { .. }) => {
                        let categories = self.store.data(x).map_err(bad)?;
                        let (Shape::Vector(n), Samples::Text(_)) =
                            (categories.shape(), categories.samples())
                        else {
                            return Err(invalid("expected a string category column"));
                        };
                        n
                    }
                    _ => self.store.array(x).map_err(bad)?.array.len(),
                };
                // Counts and histogram bins are derived from one column.
                if matches!(bars, Some(Bars::Count { .. } | Bars::Histogram { .. })) {
                    if trace.x != trace.y {
                        return Err(invalid("a count or histogram needs one input column"));
                    }
                } else if rows != self.store.array(trace.y.as_str()).map_err(bad)?.array.len() {
                    return Err(invalid("incompatible trace arrays"));
                }
            }
        }
        Ok(())
    }

    /// Write all logical files, ending with the manifest. The revision
    /// identifies one explicit save. Start with 1 for a new folder.
    pub fn stage(&self, stage: &mut impl Stage, revision: u64) -> io::Result<()> {
        let manifest = self.manifest(revision);
        manifest.check()?;
        self.check()?;
        let mut folders = BTreeMap::<String, Contents>::new();
        for (path, kind) in self.store.index().entries {
            if let Metadata::Folder = kind {
                folders.insert(
                    path.clone(),
                    Contents {
                        note: note(&self.store, &path)?,
                        children: Vec::new(),
                    },
                );
            }
            let Some((parent, name)) = path.rsplit_once('.') else {
                continue;
            };
            portable(name)?;
            let key = name.to_owned();
            let child = match kind {
                Metadata::Folder => Child::Folder { name: key },
                Metadata::Array { .. } => {
                    let data = self.store.data(&path).map_err(bad)?;
                    let text = arrays::write(stage, &data_path(&path), data)?;
                    Child::Array { name: key, text }
                }
                Metadata::Number | Metadata::Text => {
                    let note = note(&self.store, &path)?;
                    match self.store.variable(&path).map_err(bad)? {
                        Variable::Number(n) => Child::Number {
                            name: key,
                            value: arrays::Number(*n),
                            note,
                        },
                        Variable::Text(s) => Child::Text {
                            name: key,
                            value: s.clone(),
                            note,
                        },
                    }
                }
            };
            folders
                .get_mut(parent)
                .ok_or_else(|| invalid("missing parent folder"))?
                .children
                .push(child);
        }
        for (path, directory) in folders {
            json(
                stage,
                &format!("{}/_folder.json", data_path(&path)),
                &Directory::Folder(directory),
            )?;
        }
        for graph in self.graphs.graphs() {
            let path = format!("graphs/{}.json", graph.id.as_str());
            // Graph fields can also be set by a native caller. Apply the
            // same validation as the render module before publishing.
            let mut encoded = Vec::new();
            write_json(&mut encoded, graph, LIMIT as u64)?;
            serde_json::from_slice::<Graph>(&encoded)?;
            stage.file(&path, &|out| out.write_all(&encoded))?;
        }
        json(stage, "sources.json", &self.sources)?;
        for (name, bytes) in &self.procedures {
            stage.file(&format!("procedures/{name}"), &|out| out.write_all(bytes))?;
        }
        stage.file("history.figc", &|out| {
            out.write_all(self.history.as_bytes())
        })?;
        json(stage, MANIFEST, &Header::Project(manifest))
    }

    /// Load and check all referenced files before returning any new state.
    /// Unknown files are ignored. No directory listings are needed.
    pub fn read(folder: &impl Folder) -> io::Result<Self> {
        Self::read_with_budget(folder, LIMIT)
    }

    /// Charge staged arrays against the space left by the current project.
    pub fn read_with_budget(folder: &impl Folder, budget: usize) -> io::Result<Self> {
        let Header::Project(m) = read_json(folder, MANIFEST, LIMIT)?;
        m.check()?;
        let names: Vec<String> = read_json(folder, "sources.json", LIMIT)?;
        unique(names.iter().map(String::as_str), false)?;
        let mut remaining = LIMIT.min(budget);
        let history = String::from_utf8(read_bytes(folder, "history.figc", &mut remaining, Some)?)
            .map_err(bad)?;
        let mut procedures = BTreeMap::new();
        for name in m.procedures {
            let bytes = read_bytes(
                folder,
                &format!("procedures/{name}"),
                &mut remaining,
                procedure_memory,
            )?;
            procedures.insert(name, bytes);
        }
        let mut graphs = Vec::new();
        for id in m.graphs {
            let graph: Graph = read_json(folder, &format!("graphs/{id}.json"), LIMIT)?;
            if graph.id.as_str() != id {
                return Err(invalid("graph ID does not match its file name"));
            }
            graphs.push(graph);
        }
        let mut store = Store::default();
        let mut pending = vec!["root".to_owned()];
        while let Some(parent) = pending.pop() {
            let Directory::Folder(dir) = read_json(
                folder,
                &format!("{}/_folder.json", data_path(&parent)),
                LIMIT,
            )?;
            store.set_note(&parent, dir.note).map_err(bad)?;
            for entry in dir.children {
                let name = match &entry {
                    Child::Folder { name }
                    | Child::Array { name, .. }
                    | Child::Number { name, .. }
                    | Child::Text { name, .. } => name,
                };
                validate_name(name).map_err(bad)?;
                portable(name)?;
                let path = format!("{parent}.{name}");
                match entry {
                    Child::Folder { .. } => {
                        store.create_folder(&path, Reject).map_err(bad)?;
                        pending.push(path);
                    }
                    Child::Array { text, .. } => {
                        let a = arrays::read(folder, &data_path(&path), text, remaining)?;
                        remaining = remaining
                            .checked_sub(a.bytes())
                            .and_then(|n| n.checked_sub(a.unit().len()))
                            .ok_or_else(|| invalid("project data exceeds the memory budget"))?;
                        store.insert_array(&path, a, Reject).map_err(bad)?;
                    }
                    Child::Number { value, note, .. } => {
                        store
                            .insert_variable(&path, Variable::Number(value.0), Reject)
                            .map_err(bad)?;
                        store.set_note(&path, note).map_err(bad)?;
                    }
                    Child::Text { value, note, .. } => {
                        remaining = remaining
                            .checked_sub(value.capacity())
                            .ok_or_else(|| invalid("project data exceeds the memory budget"))?;
                        store
                            .insert_variable(&path, Variable::Text(value), Reject)
                            .map_err(bad)?;
                        store.set_note(&path, note).map_err(bad)?;
                    }
                }
            }
        }
        if m.current != "root" && !m.current.starts_with("root.") {
            return Err(invalid("current folder must be an absolute path"));
        }
        store.change_folder(&m.current).map_err(bad)?;
        let result = Self {
            app_version: m.app_version,
            created_ms: m.created_ms,
            modified_ms: m.modified_ms,
            store,
            graphs: Model::try_from(graphs).map_err(bad)?,
            sources: names.into_iter().collect(),
            procedures,
            history,
        };
        result.check()?;
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_budget_counts_escapes_and_line_endings() {
        let header = Header::Project(Project::new(0).manifest(1));
        for doc in [
            serde_json::to_value(header).unwrap(),
            serde_json::json!({"note": "\0\0\0"}),
        ] {
            let mut expected = serde_json::to_vec_pretty(&doc).unwrap();
            expected.push(b'\n');
            let limit = expected.len() as u64;
            for shortage in [1, 6] {
                let mut partial = Vec::new();
                assert!(write_json(&mut partial, &doc, limit - shortage).is_err());
                assert!(partial.len() as u64 <= limit - shortage);
            }
            let mut result = Vec::new();
            write_json(&mut result, &doc, limit).unwrap();
            assert_eq!(result, expected);
        }
    }

    #[test]
    fn portable_procedures_check_the_whole_set() {
        assert!(validate_procedure_names(["line fit.figf", "Å.figf"]).is_ok());
        assert!(validate_procedure_names(["a.figf", "A.figf"]).is_err());
        for name in [
            "CON.figf",
            "lpt1.test.figf",
            "dir/a.figf",
            ".figf",
            "a.figc",
        ] {
            assert!(validate_procedure_names([name]).is_err(), "{name}");
        }
    }
}
