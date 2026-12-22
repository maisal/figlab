//! A fresh virtual project per case. Script names only index the fixture map.

use crate::{Project, run_sync};
use figlab_core::store::Store;
use figlab_graph::{GraphError, Model, Operation};
use figlab_render::TextShaper;
use figlab_runner::{ExportError, Host, Input, Session};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
};

type Sources = BTreeMap<String, BTreeMap<String, PathBuf>>;

fn inputs(dir: &Path) -> io::Result<Sources> {
    let mut sources = Sources::new();
    if !dir.try_exists()? {
        return Ok(sources);
    }
    let name = |entry: &fs::DirEntry| {
        entry
            .file_name()
            .into_string()
            .map_err(|_| io::Error::other("expected a UTF-8 fixture name"))
    };
    for source in fs::read_dir(dir)? {
        let source = source?;
        if !source.file_type()?.is_dir() {
            return Err(io::Error::other("expected source directories under inputs"));
        }
        let files = sources.entry(name(&source)?).or_default();
        for file in fs::read_dir(source.path())? {
            let file = file?;
            if !file.file_type()?.is_file() {
                return Err(io::Error::other("expected regular files in each source"));
            }
            files.insert(name(&file)?, file.path());
        }
    }
    Ok(sources)
}

struct Fixture {
    project: Project,
    sources: Sources,
    written: BTreeSet<String>,
    input_error: Option<String>,
}

impl Host for Fixture {
    fn show_help(&mut self, _page: figlab_lang::help::Page<'_>) {
        // Standard output belongs to the test report.
    }

    async fn check_source(&mut self, source: &str) -> Result<(), String> {
        self.sources
            .contains_key(source)
            .then_some(())
            .ok_or_else(|| "missing source".into())
    }

    async fn read_csv(&mut self, source: &str, file: &str) -> Result<Input, String> {
        let path = self
            .sources
            .get(source)
            .and_then(|s| s.get(file))
            .ok_or("missing input")?;
        // Failure to read an existing fixture is a suite error. It must
        // never satisfy a script that expects a missing file diagnostic.
        let bytes = fs::read(path).map_err(|error| {
            self.input_error = Some(format!("{}: {error}", path.display()));
            "cannot read fixture"
        })?;
        Ok(Input {
            bytes,
            modified_ms: 0,
        })
    }

    async fn apply(&mut self, operation: Operation) -> Result<(), GraphError> {
        self.project.apply(operation).await
    }

    async fn export_svg(
        &mut self,
        graph: &str,
        file: &str,
        store: &Store,
    ) -> Result<(), ExportError> {
        self.project.graph_svg(graph, store)?;
        self.written.insert(file.to_owned());
        Ok(())
    }
}

pub(super) fn run(
    session: &mut Session,
    source: &Path,
    bytes: &[u8],
) -> Result<(Vec<Value>, Vec<String>), String> {
    let dir = source.with_file_name("inputs");
    let mut host = Fixture {
        project: Project {
            model: Model::default(),
            shaper: TextShaper::bundled().map_err(|e| e.to_string())?,
        },
        sources: inputs(&dir).map_err(|e| format!("{}: {e}", dir.display()))?,
        written: BTreeSet::new(),
        input_error: None,
    };
    let errors = run_sync(session, &mut host, bytes)
        .err()
        .into_iter()
        .map(|e| json!({"code":e.code, "line":e.at.line, "column":e.at.column}))
        .collect();
    if let Some(message) = host.input_error {
        return Err(message);
    }
    Ok((errors, host.written.into_iter().collect()))
}
